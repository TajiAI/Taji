//! Keyed: a taji-plugin/1 process serving `keyed.ticks` of `index:$TOY` (history) and `index:$WS` and
//! `index:$SSE` (live) from a vendor that wants a key, built against `schema/taji.json` alone. It holds only
//! the key's marker: every request goes through the relay (`TAJI_RELAY` set, at `HTTP_PROXY`'s `host:port`)
//! to the vendor named in argv[1]. `check` reads
//! `/v1/check` with the marker in a header, `read` `/v1/rows` with it in the query, `$WS` is a websocket at
//! `/v1/socket?token=<marker>` that is sent the marker in an auth message, `$SSE` a streamed `/v1/stream` read
//! chunk by chunk. The first line each stream receives is appended to `seen.log` in `HOME`; its ticks are pushed.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

type Refused = (u16, &'static str, String);

struct Plugin {
    out: Mutex<std::io::Stdout>,
    vendor: String,
    relay: String,
    marker: Option<String>,
    seen: PathBuf,
    /// Each open sub's stop flag.
    open: Mutex<HashMap<u64, Arc<AtomicBool>>>,
}

/// An answer's body as the relay frames it: chunked, or a `content-length` (a refusal, a bodiless answer).
struct Body {
    from: BufReader<TcpStream>,
    chunked: bool,
    left: u64,
    chunks: u64,
    done: bool,
}

impl Read for Body {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.left == 0 && !self.done {
            if !self.chunked {
                self.done = true;
            } else {
                let mut line = String::new();
                if self.chunks > 0 {
                    self.from.read_line(&mut line)?;
                    line.clear();
                }
                self.from.read_line(&mut line)?;
                let size = line.split(';').next().unwrap_or_default().trim();
                self.left = u64::from_str_radix(size, 16).map_err(std::io::Error::other)?;
                self.done = self.left == 0;
                self.chunks += 1;
            }
        }
        if self.done {
            return Ok(0);
        }
        let n = buf.len().min(self.left as usize);
        let n = self.from.read(&mut buf[..n])?;
        self.left -= n as u64;
        Ok(n)
    }
}

impl Plugin {
    fn send(&self, msg: &Value) {
        let mut out = self.out.lock().expect("stdout");
        let _ = writeln!(out, "{msg}");
        let _ = out.flush();
    }

    fn refuse(&self, id: &Value, (status, error, reason): Refused) {
        let refusal = json!({ "status": status, "error": error, "reason": reason });
        self.send(&json!({ "id": id, "refusal": refusal }));
    }

    /// The line a stream received first.
    fn saw(&self, line: &str) {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.seen);
        let _ = file.and_then(|mut f| writeln!(f, "{line}"));
    }

    /// `GET /http/<vendor><path>` through the relay with `header` (a whole header line): the status and the body.
    fn get(&self, path: &str, header: &str) -> Result<(u16, Body), String> {
        let relay = |e: std::io::Error| format!("relay: {e}");
        let mut s = TcpStream::connect(&self.relay).map_err(relay)?;
        let (vendor, host) = (&self.vendor, &self.relay);
        write!(s, "GET /http/{vendor}{path} HTTP/1.1\r\nHost: {host}\r\n{header}\r\nConnection: close\r\n\r\n")
            .map_err(relay)?;
        let mut from = BufReader::new(s);
        let (mut status, mut chunked, mut left) = (0, false, 0);
        for n in 0.. {
            let mut line = String::new();
            from.read_line(&mut line).map_err(relay)?;
            let line = line.trim_end().to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if n == 0 {
                status = line
                    .split(' ')
                    .nth(1)
                    .and_then(|c| c.parse().ok())
                    .ok_or("relay: no status")?;
            } else if let Some(len) = line.strip_prefix("content-length:") {
                left = len.trim().parse().unwrap_or(0);
            } else if line.starts_with("transfer-encoding:") && line.contains("chunked") {
                chunked = true;
            }
        }
        Ok((
            status,
            Body {
                from,
                chunked,
                left,
                chunks: 0,
                done: false,
            },
        ))
    }

    fn read(&self, ask: &Value) -> Result<Value, Refused> {
        let Some(marker) = &self.marker else {
            return Err((422, "not_linked", "Keyed has no key linked.".into()));
        };
        if ask["product"] != "keyed.ticks" || ask["asked"] != "$TOY" {
            return Err((404, "not_listed", "Keyed lists $TOY alone.".into()));
        }
        let (from, to) = (
            ask["from"].as_i64().unwrap_or(i64::MIN),
            ask["to"].as_i64().unwrap_or(i64::MAX),
        );
        let unreachable = |e: String| (502, "unreachable", e);
        let (status, mut body) = self
            .get(&format!("/v1/rows?apikey={marker}"), "")
            .map_err(unreachable)?;
        let mut text = String::new();
        body.read_to_string(&mut text)
            .map_err(|e| unreachable(e.to_string()))?;
        if status != 200 {
            return Err((status.max(400), "vendor", text.chars().take(200).collect()));
        }
        let rows: Vec<Value> =
            serde_json::from_str(&text).map_err(|e| unreachable(e.to_string()))?;
        let held = rows.into_iter().filter(|row| {
            row["ts_utc"]
                .as_i64()
                .is_some_and(|ts| (from..to).contains(&ts))
        });
        Ok(json!({ "rows": held.collect::<Vec<_>>() }))
    }

    fn check(&self) -> Result<Value, Refused> {
        let Some(marker) = &self.marker else {
            return Err((401, "not_linked", "Keyed was greeted with no key.".into()));
        };
        let (status, mut body) = self
            .get("/v1/check", &format!("x-api-key: {marker}\r\n"))
            .map_err(|e| (502, "unreachable", e))?;
        let mut text = String::new();
        let _ = body.read_to_string(&mut text);
        match status {
            200 => Ok(json!({})),
            401 | 403 => Err((status, "vendor", text.chars().take(200).collect())),
            _ => Err((502, "unreachable", format!("{status}: {text}"))),
        }
    }

    /// Replaces the open subs with `set`: those no longer in it stop, the new ones start.
    fn subscribe(self: &Arc<Self>, set: &[Value]) {
        let mut open = self.open.lock().expect("open");
        let subs: Vec<(u64, String)> = (set.iter())
            .filter_map(|s| Some((s["sub"].as_u64()?, s["asked"].as_str()?.to_string())))
            .collect();
        open.retain(|sub, stop| {
            let kept = subs.iter().any(|(s, _)| s == sub);
            if !kept {
                stop.store(true, Ordering::SeqCst);
            }
            kept
        });
        for (sub, asked) in subs {
            if open.contains_key(&sub) {
                continue;
            }
            let stop = Arc::new(AtomicBool::new(false));
            open.insert(sub, stop.clone());
            let p = self.clone();
            std::thread::spawn(move || {
                let ended = match asked.as_str() {
                    "$WS" => p.socket(sub, &stop),
                    "$SSE" => p.sse(sub, &stop),
                    _ => Err((404, "Keyed lists $WS and $SSE alone.".into())),
                };
                if let (Err((status, reason)), false) = (ended, stop.load(Ordering::SeqCst)) {
                    p.send(&json!({ "end": { "sub": sub, "status": status, "reason": reason } }));
                }
            });
        }
    }

    /// One tick's row, pushed.
    fn push(&self, sub: u64, tick: &Value) {
        let row = json!({ "ts_utc": tick["ts_utc"], "price": tick["price"] });
        self.send(&json!({ "push": { "sub": sub, "rows": [row] } }));
    }

    /// `$SSE`: `/v1/stream` read line by line as its chunks arrive.
    fn sse(&self, sub: u64, stop: &AtomicBool) -> Result<(), (u16, String)> {
        let marker = self
            .marker
            .as_deref()
            .ok_or((403, "Keyed has no key linked.".to_string()))?;
        let (status, body) = self
            .get("/v1/stream", &format!("x-api-key: {marker}\r\n"))
            .map_err(|e| (502, e))?;
        if status != 200 {
            return Err((
                if status == 401 || status == 403 {
                    403
                } else {
                    502
                },
                format!("the vendor answered {status}"),
            ));
        }
        let mut lines = BufReader::new(body).lines();
        let first = lines
            .next()
            .ok_or((502, "the stream ended at once".to_string()))?
            .map_err(|e| (502, e.to_string()))?;
        self.saw(&first);
        for line in lines {
            if stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            let line = line.map_err(|e| (502, format!("stream: {e}")))?;
            let tick: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
            if tick["tick"].is_number() {
                self.push(sub, &tick);
            }
        }
        Err((502, "the vendor closed the stream".into()))
    }

    /// `$WS`: `/v1/socket?token=<marker>` through the relay, the marker sent again in its auth message.
    fn socket(&self, sub: u64, stop: &AtomicBool) -> Result<(), (u16, String)> {
        let marker = self
            .marker
            .as_deref()
            .ok_or((403, "Keyed has no key linked.".to_string()))?;
        let mut ws = self
            .upgrade(&format!("/v1/socket?token={marker}"))
            .map_err(|e| (502, e))?;
        let auth = json!({ "action": "auth", "key": marker }).to_string();
        let io = |e: std::io::Error| (502, format!("stream: {e}"));
        frame(&mut ws, 1, auth.as_bytes()).map_err(io)?;
        let mut first = true;
        loop {
            let (op, payload) = unframe(&mut ws).map_err(io)?;
            if stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            match op {
                1 if first => {
                    first = false;
                    self.saw(&String::from_utf8_lossy(&payload));
                }
                1 => {
                    let tick: Value = serde_json::from_slice(&payload).unwrap_or(Value::Null);
                    if tick["tick"].is_number() {
                        self.push(sub, &tick);
                    }
                }
                8 => return Err((403, "the vendor closed the stream".into())),
                9 => frame(&mut ws, 10, &payload).map_err(io)?,
                _ => {}
            }
        }
    }

    fn upgrade(&self, path: &str) -> Result<TcpStream, String> {
        let relay = |e: std::io::Error| format!("relay: {e}");
        let mut s = TcpStream::connect(&self.relay).map_err(relay)?;
        let (vendor, host) = (&self.vendor, &self.relay);
        write!(
            s,
            "GET /ws/{vendor}{path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: a2V5ZWQtcGx1Z2luLWtleQ==\r\nSec-WebSocket-Version: 13\r\n\r\n"
        )
        .map_err(relay)?;
        let (mut head, mut byte) = (Vec::new(), [0u8; 1]);
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut byte).map_err(relay)?;
            head.push(byte[0]);
        }
        let head = String::from_utf8_lossy(&head);
        if head.starts_with("HTTP/1.1 101") {
            return Ok(s);
        }
        let mut rest = String::new();
        let _ = s.read_to_string(&mut rest);
        Err(format!(
            "the relay answered {}: {}",
            head.lines().next().unwrap_or_default(),
            rest.trim()
        ))
    }
}

/// A client frame, masked as RFC 6455 requires of a client.
fn frame(s: &mut TcpStream, op: u8, payload: &[u8]) -> std::io::Result<()> {
    // A mask needs entropy, not the time: the nanoseconds serve.
    #[allow(clippy::disallowed_methods)]
    let mask = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(7, |d| d.subsec_nanos())
        .to_be_bytes();
    let mut f = vec![0x80 | op];
    match payload.len() {
        n if n < 126 => f.push(0x80 | n as u8),
        n if n < 65536 => f.extend([0x80 | 126, (n >> 8) as u8, n as u8]),
        n => {
            f.push(0x80 | 127);
            f.extend((n as u64).to_be_bytes());
        }
    }
    f.extend(mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    s.write_all(&f)
}

fn unframe(s: &mut TcpStream) -> std::io::Result<(u8, Vec<u8>)> {
    let mut h = [0u8; 2];
    s.read_exact(&mut h)?;
    let mut len = u64::from(h[1] & 0x7f);
    if len == 126 {
        let mut b = [0u8; 2];
        s.read_exact(&mut b)?;
        len = u64::from(u16::from_be_bytes(b));
    } else if len == 127 {
        let mut b = [0u8; 8];
        s.read_exact(&mut b)?;
        len = u64::from_be_bytes(b);
    }
    let mut payload = vec![0u8; len as usize];
    s.read_exact(&mut payload)?;
    Ok((h[0] & 0x0f, payload))
}

fn main() {
    let vendor = std::env::args()
        .nth(1)
        .expect("argv[1]: the vendor's ip:port");
    let relay = std::env::var("TAJI_RELAY")
        .and_then(|_| std::env::var("HTTP_PROXY"))
        .unwrap_or_default();
    let relay = relay
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();
    let seen = PathBuf::from(std::env::var("HOME").expect("HOME")).join("seen.log");
    println!(
        "{}",
        json!({ "hello": "taji-plugin/1", "id": "keyed", "version": "0.1.0" })
    );
    let mut lines = BufReader::new(std::io::stdin()).lines();
    let Some(Ok(hello)) = lines.next() else {
        return;
    };
    let hello: Value = serde_json::from_str(&hello).unwrap_or(Value::Null);
    let marker = hello["login"]["secrets"]["key"].as_str().map(String::from);
    eprintln!("keyed: greeted, linked={}, relay={relay}", marker.is_some());
    let p = Arc::new(Plugin {
        out: Mutex::new(std::io::stdout()),
        vendor,
        relay,
        marker,
        seen,
        open: Mutex::default(),
    });
    for line in lines.map_while(Result::ok) {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let id = msg["id"].clone();
        if id.is_null() {
            continue;
        }
        if let Some(ask) = msg.get("read").cloned() {
            let p = p.clone();
            std::thread::spawn(move || match p.read(&ask) {
                Ok(ok) => p.send(&json!({ "id": id, "ok": ok })),
                Err(refusal) => p.refuse(&id, refusal),
            });
        } else if msg.get("check").is_some() {
            let p = p.clone();
            std::thread::spawn(move || match p.check() {
                Ok(ok) => p.send(&json!({ "id": id, "ok": ok })),
                Err(refusal) => p.refuse(&id, refusal),
            });
        } else if let Some(set) = msg["subscribe"]["subs"].as_array() {
            p.send(&json!({ "id": id, "ok": {} }));
            p.subscribe(set);
        } else {
            let sentence = "Keyed answers read, subscribe and check.".into();
            p.refuse(&id, (400, "unknown_kind", sentence));
        }
    }
}
