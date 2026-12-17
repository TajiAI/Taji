//! `GET /read/ui/capture` and `POST /verb/ui/captured`: the window's pixels
//! for the agent. The read is held on its connection thread until a page
//! posts its answer or [`WAIT`] runs out; only a page's `/ws/live` hears the
//! ask, so how many page sockets listen is how the kernel knows a window is up.
//! `as=text` asks for a pane's rendered text instead of its pixels: the page
//! posts `rendered`, which the read answers as JSON. A `no_window` post
//! answers only once every page that heard the ask has said it: a plain
//! browser page says it at once, and Taji's window beside it still answers.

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
    held: Mutex<HashMap<Uuid, Held>>,
    asks: broadcast::Sender<CaptureAsk>,
}

/// A held read's answer, the pages that heard its ask (`usize::MAX` until it is framed) and how many have said `no_window`.
struct Held {
    answer: mpsc::SyncSender<Reply>,
    heard: usize,
    no_window: usize,
    kind: CaptureAs,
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
    /// `png` for the picture, `text` for the pane's rendered text.
    #[serde(rename = "as")]
    pub kind: CaptureAs,
}

/// The most text a page may post, in bytes.
const TEXT_BYTES: usize = 64 * 1024;

/// What a pane drew, as `as=text` answers it.
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rendered {
    /// The pane's `innerText`, at most 64 KiB.
    text: String,
    /// The visible `aria-label`s in document order.
    labels: Vec<String>,
    /// Whether anything was cut.
    truncated: bool,
    /// Whose pane it is, from the frame's grant; `null` for Taji's own.
    #[serde(default)]
    drawn_by: Option<DrawnBy>,
}

/// The plugin a framed pane belongs to.
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawnBy {
    /// The id of the plugin whose pane drew it.
    plugin: String,
    source: DrawnSource,
}

/// How the plugin came to Taji.
#[derive(serde::Serialize, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DrawnSource {
    Written,
    Installed,
}

/// What a capture answers: the pane's pixels or its text.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptureAs {
    Png,
    Text,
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

/// The page's answer to `changed ui/capture`: a PNG, a pane's text, or why there is none.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Captured {
    /// The `id` the `changed` frame's `record` carried.
    id: String,
    /// The PNG in base64.
    #[serde(default)]
    png: Option<String>,
    /// The pane's text, for an `as=text` ask.
    #[serde(default)]
    rendered: Option<Rendered>,
    /// Why there is no answer; exactly one of `png`, `rendered` and `error` is sent.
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
        let (mut of, mut pane, mut kind) = (CaptureOf::Pane, None, CaptureAs::Png);
        for (key, value) in query.split('&').filter_map(|pair| pair.split_once('=')) {
            match (key, value) {
                ("of", "window") => of = CaptureOf::Window,
                ("of", "pane") => of = CaptureOf::Pane,
                ("pane", _) => pane = Some(unescape(value)),
                ("as", "png") => kind = CaptureAs::Png,
                ("as", "text") => kind = CaptureAs::Text,
                _ => {
                    return bad_ask("a capture takes `of=window`, `pane=<id>` or `as=png|text`");
                }
            }
        }
        if kind == CaptureAs::Text && of == CaptureOf::Window {
            return bad_ask("`as=text` reads one pane: it takes no `of=window`");
        }
        let id = taji_types::ids::mint("capture");
        let (answer, answered) = mpsc::sync_channel(1);
        self.held.lock().expect("never poisoned").insert(
            id,
            Held {
                answer,
                heard: usize::MAX,
                no_window: 0,
                kind,
            },
        );
        let ask = CaptureAsk {
            kind: "changed",
            path: "ui/capture",
            record: CaptureRecord {
                id: id.to_string(),
                of,
                pane,
                kind,
            },
        };
        let reply = match self.asks.send(ask) {
            Err(_) => no_window(),
            Ok(heard) => {
                let mut all = self.held.lock().expect("never poisoned");
                if let Some(held) = all.get_mut(&id) {
                    held.heard = heard;
                    if held.no_window >= heard {
                        let _ = all.remove(&id).map(|held| held.answer.send(no_window()));
                    }
                }
                drop(all);
                answered.recv_timeout(self.wait).unwrap_or_else(|_| {
                    Reply::refusal(Code::Capture, "no window answered the capture in time")
                })
            }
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
        let mut said_no_window = matches!(
            (&body.png, &body.rendered, &body.error),
            (None, None, Some(CaptureFailure::NoWindow))
        );
        let sent = match (&body.png, &body.rendered) {
            (Some(_), None) => Some(CaptureAs::Png),
            (None, Some(_)) => Some(CaptureAs::Text),
            _ => None,
        };
        let mut answer = match (body.png, body.rendered, body.error) {
            (None, Some(rendered), None) => {
                if rendered.text.len() > TEXT_BYTES {
                    return bad_ask("a rendered text is at most 64 KiB");
                }
                Reply::json(200, &serde_json::to_value(&rendered).expect("text prints"))
            }
            (Some(png), None, None) => {
                match base64::engine::general_purpose::STANDARD.decode(png) {
                    Ok(png) => Reply {
                        status: 200,
                        content_type: "image/png",
                        body: png,
                        pending: None,
                        served: Vec::new(),
                        data_origin: Vec::new(),
                    },
                    Err(_) => return bad_ask("png is not base64"),
                }
            }
            (None, None, Some(CaptureFailure::NoWindow)) => no_window(),
            (None, None, Some(CaptureFailure::NoPane)) => {
                Reply::refusal(Code::NoPane, "the window shows no such pane")
            }
            _ => {
                return bad_ask(
                    "a capture is {id, png}, {id, rendered} or {id, error: no_window|no_pane}",
                );
            }
        };
        let mut all = self.held.lock().expect("never poisoned");
        let Some((id, held)) = Uuid::parse_str(&body.id)
            .ok()
            .and_then(|id| all.get_mut(&id).map(|held| (id, held)))
        else {
            return Reply::refusal(Code::NoCapture, "no capture is waiting under that id");
        };
        if sent.is_some_and(|sent| sent != held.kind) {
            (answer, said_no_window) = (no_window(), true);
        }
        if said_no_window {
            held.no_window += 1;
            if held.no_window < held.heard {
                return Reply::empty();
            }
        }
        let held = all.remove(&id).expect("held above");
        let _ = held.answer.send(answer);
        Reply::empty()
    }
}

fn no_window() -> Reply {
    Reply::refusal(Code::NoWindow, "no Taji window is open to capture")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A held read of `query` against a page that answers with `answer`: the read's reply, the frame it heard and the post's reply.
    fn asked(
        query: &'static str,
        answer: impl FnOnce(&serde_json::Value) -> serde_json::Value,
    ) -> (Reply, serde_json::Value, Reply) {
        let capture = std::sync::Arc::new(Capture::new(Duration::from_secs(5)));
        let mut page = capture.page();
        let held = std::thread::spawn({
            let capture = capture.clone();
            move || capture.read(query)
        });
        let until = std::time::Instant::now() + Duration::from_secs(5);
        let ask = loop {
            match page.try_recv() {
                Ok(ask) => break ask,
                Err(_) if std::time::Instant::now() > until => panic!("no ask was framed"),
                Err(_) => std::thread::yield_now(),
            }
        };
        let frame = serde_json::to_value(&ask).expect("a frame");
        let posted = capture.captured(answer(&frame["record"]).to_string().as_bytes());
        (held.join().expect("the read answers"), frame, posted)
    }

    fn json(reply: &Reply) -> serde_json::Value {
        serde_json::from_slice(&reply.body).expect("a JSON body")
    }

    #[test]
    fn a_text_ask_frames_as_text_and_is_answered_by_the_rendered_post() {
        let (read, frame, posted) = asked("pane=p1&as=text", |record| {
            serde_json::json!({ "id": record["id"], "rendered": {
                "text": "AAPL\t190.10", "labels": ["open 189"], "truncated": false,
                "drawn_by": { "plugin": "scan", "source": "written" },
            } })
        });
        assert_eq!(frame["record"]["as"], "text");
        assert_eq!(frame["record"]["pane"], "p1");
        assert_eq!(posted.status, 204);
        assert_eq!((read.status, read.content_type), (200, "application/json"));
        let body = json(&read);
        assert_eq!(body["text"], "AAPL\t190.10");
        assert_eq!(body["labels"], serde_json::json!(["open 189"]));
        assert_eq!(body["truncated"], false);
        assert_eq!(body["drawn_by"]["plugin"], "scan");
        assert_eq!(body["drawn_by"]["source"], "written");
    }

    #[test]
    fn a_built_ins_text_has_no_drawn_by() {
        let (read, _, _) = asked("pane=p1&as=text", |record| {
            serde_json::json!({ "id": record["id"], "rendered": {
                "text": "x", "labels": [], "truncated": false, "drawn_by": null,
            } })
        });
        assert_eq!(read.status, 200);
        assert!(json(&read)["drawn_by"].is_null());
    }

    #[test]
    fn an_answer_of_the_other_kind_is_no_window() {
        let (read, _, posted) = asked(
            "pane=p1&as=text",
            |record| serde_json::json!({ "id": record["id"], "png": "" }),
        );
        assert_eq!((posted.status, read.status), (204, 409));
        assert_eq!(json(&read)["error"], "no_window");
        let (read, _, posted) = asked("pane=p1", |record| {
            serde_json::json!({ "id": record["id"], "rendered": {
                "text": "x", "labels": [], "truncated": false, "drawn_by": null,
            } })
        });
        assert_eq!((posted.status, read.status), (204, 409));
    }

    #[test]
    fn a_png_ask_frames_as_png() {
        let (_, frame, _) = asked(
            "pane=p1",
            |record| serde_json::json!({ "id": record["id"], "error": "no_pane" }),
        );
        assert_eq!(frame["record"]["as"], "png");
    }

    #[test]
    fn a_text_ask_of_the_window_is_400_and_asks_no_page() {
        let capture = Capture::new(Duration::from_millis(20));
        let mut page = capture.page();
        let reply = capture.read("of=window&as=text");
        assert_eq!(reply.status, 400);
        assert_eq!(json(&reply)["error"], "bad_ask");
        assert!(page.try_recv().is_err());
        assert_eq!(capture.read("as=word").status, 400);
    }

    #[test]
    fn a_post_with_both_png_and_rendered_is_refused() {
        let (read, _, posted) = asked("as=text", |record| {
            serde_json::json!({ "id": record["id"], "png": "", "rendered": {
                "text": "", "labels": [], "truncated": false, "drawn_by": null,
            } })
        });
        assert_eq!(posted.status, 400);
        assert_eq!(read.status, 504);
    }

    #[test]
    fn a_text_of_64_kib_and_one_byte_is_400_and_64_kib_is_kept() {
        let rendered = |bytes: usize| {
            move |record: &serde_json::Value| {
                serde_json::json!({ "id": record["id"], "rendered": {
                    "text": "a".repeat(bytes), "labels": [], "truncated": false, "drawn_by": null,
                } })
            }
        };
        let (read, _, posted) = asked("as=text", rendered(64 * 1024 + 1));
        assert_eq!(posted.status, 400);
        assert_eq!(read.status, 504);
        let (read, _, posted) = asked("as=text", rendered(64 * 1024));
        assert_eq!((posted.status, read.status), (204, 200));
    }

    #[test]
    fn a_no_window_waits_for_every_page_that_heard_the_ask() {
        let capture = std::sync::Arc::new(Capture::new(Duration::from_secs(5)));
        let (mut window, mut plain) = (capture.page(), capture.page());
        let held = std::thread::spawn({
            let capture = capture.clone();
            move || capture.read("pane=p1&as=text")
        });
        let ask = loop {
            if let Ok(ask) = plain.try_recv() {
                break ask;
            }
            std::thread::yield_now();
        };
        assert!(window.try_recv().is_ok());
        let said = |body: serde_json::Value| capture.captured(body.to_string().as_bytes()).status;
        let id = ask.record.id;
        assert_eq!(
            said(serde_json::json!({ "id": id, "error": "no_window" })),
            204
        );
        let rendered = serde_json::json!({ "id": id, "rendered": {
            "text": "SPY\t731.25", "labels": [], "truncated": false, "drawn_by": null,
        } });
        assert_eq!(said(rendered), 204);
        let read = held.join().expect("the read answers");
        assert_eq!(read.status, 200);
        assert_eq!(json(&read)["text"], "SPY\t731.25");

        let both = std::thread::spawn({
            let capture = capture.clone();
            move || capture.read("pane=p1")
        });
        let ask = loop {
            if let Ok(ask) = plain.try_recv() {
                break ask;
            }
            std::thread::yield_now();
        };
        let no_window = serde_json::json!({ "id": ask.record.id, "error": "no_window" });
        assert_eq!(said(no_window.clone()), 204);
        assert_eq!(said(no_window), 204);
        assert_eq!(both.join().expect("the read answers").status, 409);
    }

    #[test]
    fn a_text_ask_no_page_hears_is_no_window() {
        let capture = Capture::new(Duration::from_millis(20));
        let reply = capture.read("pane=p1&as=text");
        assert_eq!(reply.status, 409);
        assert_eq!(json(&reply)["error"], "no_window");
    }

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
