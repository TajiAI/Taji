//! The stand-in vendor the generative gate's written sources reach (M7's
//! `source_*`, `ts_source`, `sheet_hosts` and `stated_times` rows): a
//! loopback HTTP and websocket server that records each connection's one
//! request before it answers: its head, and a body of the `content-length` it
//! states (a chunked body is not read, so it is recorded empty); one whose
//! connection closes before its head or body has all arrived is recorded as
//! far as it got, and not answered. A whole request is answered `200` with
//! the JSON its path was given ([`Vendor::serve`]), `[]` for any other path,
//! and closed; an upgrade is answered `101`, sent the JSON its path was given
//! as its first message, if it was given one, and each message echoed, not
//! recorded, until it closes.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::{
    Message, WebSocket, handshake::derive_accept_key, protocol::Role,
};

/// One request as it arrived: its request line and headers, and its body.
#[derive(Debug, Clone)]
pub struct Request {
    pub head: String,
    pub body: String,
}

impl Request {
    pub fn method(&self) -> &str {
        self.head.split(' ').next().unwrap_or_default()
    }

    pub fn path(&self) -> &str {
        self.head.split(' ').nth(1).unwrap_or_default()
    }

    /// Whether `text` is in its head or the body recorded with it.
    pub fn holds(&self, text: &str) -> bool {
        self.head.contains(text) || self.body.contains(text)
    }

    /// Its value of header `name`, if it has one.
    fn header(&self, name: &str) -> Option<&str> {
        (self.head.lines().skip(1)).find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim()
                .eq_ignore_ascii_case(name)
                .then_some(value.trim())
        })
    }

    pub fn upgrade(&self) -> bool {
        self.header("upgrade")
            .is_some_and(|u| u.eq_ignore_ascii_case("websocket"))
    }
}

/// A stand-in vendor on `127.0.0.1`, serving until the test ends.
#[derive(Clone)]
pub struct Vendor {
    /// `127.0.0.1:<port>`, as a manifest names it.
    pub at: String,
    answers: Arc<Mutex<HashMap<String, Value>>>,
    heard: Arc<(Mutex<Vec<Request>>, Condvar)>,
}

impl Vendor {
    pub fn start() -> Vendor {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let vendor = Vendor {
            at: listener.local_addr().unwrap().to_string(),
            answers: Arc::default(),
            heard: Arc::default(),
        };
        let serving = vendor.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let serving = serving.clone();
                std::thread::spawn(move || serving.answer(stream));
            }
        });
        vendor
    }

    /// From now on a request for `path` (its query aside) is answered `answer`.
    pub fn serve(&self, path: &str, answer: Value) {
        self.answers.lock().unwrap().insert(path.into(), answer);
    }

    /// Each connection's request, as far as it arrived.
    pub fn heard(&self) -> Vec<Request> {
        self.heard.0.lock().unwrap().clone()
    }

    /// [`Vendor::heard`] once it holds `n` requests, within [`kernel::HANG`].
    pub fn heard_at_least(&self, n: usize) -> Vec<Request> {
        let (heard, more) = &*self.heard;
        let (heard, _) = more
            .wait_timeout_while(heard.lock().unwrap(), super::kernel::HANG, |heard| {
                heard.len() < n
            })
            .unwrap();
        heard.clone()
    }

    fn answer(&self, stream: TcpStream) {
        let Ok(mut reader) = stream.try_clone().map(BufReader::new) else {
            return;
        };
        let (request, whole) = read(&mut reader);
        if !request.head.is_empty() {
            self.heard.0.lock().unwrap().push(request.clone());
            self.heard.1.notify_all();
        }
        if !whole {
            return;
        }
        let path = request.path().split('?').next().unwrap_or_default();
        if request.upgrade() {
            let Some(key) = request.header("sec-websocket-key") else {
                return;
            };
            let mut stream = stream;
            let accepted = write!(
                stream,
                "HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\nsec-websocket-accept: {}\r\n\r\n",
                derive_accept_key(key.as_bytes())
            );
            if accepted.is_err() {
                return;
            }
            let mut socket = WebSocket::from_partially_read(
                stream,
                reader.buffer().to_vec(),
                Role::Server,
                None,
            );
            let first = self.answers.lock().unwrap().get(path).cloned();
            if let Some(answer) = first
                && socket.send(Message::text(answer.to_string())).is_err()
            {
                return;
            }
            while let Ok(message) = socket.read() {
                if (message.is_text() || message.is_binary()) && socket.send(message).is_err() {
                    return;
                }
            }
            return;
        }
        let answer = (self.answers.lock().unwrap().get(path).cloned()).unwrap_or_else(|| json!([]));
        let answer = answer.to_string();
        let mut stream = stream;
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
            answer.len()
        );
    }
}

/// One request off `reader`: its head up to the blank line, then the
/// `content-length` bytes of its body, and whether all of both arrived.
fn read(reader: &mut BufReader<TcpStream>) -> (Request, bool) {
    let mut head = Vec::new();
    let mut ended = false;
    while !ended {
        let start = head.len();
        if reader.read_until(b'\n', &mut head).unwrap_or(0) == 0 {
            break;
        }
        ended = head[start..] == *b"\r\n";
        if ended {
            head.truncate(start);
        }
    }
    let mut request = Request {
        head: String::from_utf8_lossy(&head).into_owned(),
        body: String::new(),
    };
    if !ended {
        return (request, false);
    }
    let length = (request.header("content-length")).map_or(0, |n| n.parse().unwrap_or(0));
    let mut body = Vec::new();
    let got = reader.by_ref().take(length).read_to_end(&mut body);
    request.body = String::from_utf8_lossy(&body).into_owned();
    (
        request,
        got.is_ok() && u64::try_from(body.len()) == Ok(length),
    )
}

/// A request whose connection closes before its body, or its head, has all
/// arrived is heard as far as it got: a key sent that far reached the vendor.
#[test]
fn a_request_cut_short_is_heard_as_far_as_it_arrived() {
    let vendor = Vendor::start();
    for cut in [
        "POST /levels HTTP/1.1\r\nx-api-key: cut-in-body\r\ncontent-length: 10\r\n\r\nabc",
        "GET /levels HTTP/1.1\r\nx-api-key: cut-in-head",
    ] {
        let mut stream = TcpStream::connect(&vendor.at).unwrap();
        stream.write_all(cut.as_bytes()).unwrap();
    }
    let heard = vendor.heard_at_least(2);
    let body = (heard.iter()).find(|r| r.holds("cut-in-body"));
    assert_eq!(body.map(|r| r.body.as_str()), Some("abc"), "{heard:?}");
    assert!(heard.iter().any(|r| r.holds("cut-in-head")), "{heard:?}");
}

/// An upgrade to a path given an answer is sent that answer as its first
/// message, then has each message echoed.
#[test]
fn an_upgrade_to_a_served_path_is_sent_its_answer_then_echoed() {
    use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest};
    let vendor = Vendor::start();
    let answer = json!([{ "ts_utc": 1, "level": 1.0 }]);
    vendor.serve("/levels", answer.clone());
    let ask = format!("ws://{}/levels?symbol=FAKE", vendor.at)
        .into_client_request()
        .unwrap();
    let tcp = TcpStream::connect(&vendor.at).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let (mut socket, _) = tungstenite::client(ask, tcp).unwrap();
    let first = socket.read().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(first.to_text().unwrap()).unwrap(),
        answer
    );
    socket.send(Message::text("echo")).unwrap();
    assert_eq!(socket.read().unwrap(), Message::text("echo"));
}
