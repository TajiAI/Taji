//! The egress engine over `Upstream`: synthetic values, loopback only.

use std::collections::BTreeMap;
use std::process::Command;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use serde_json::json;
use taji_brokerage::egress::harness::{Sent, Upstream, fixed, golden};
use taji_brokerage::egress::{Egress, Frame, Grant, Keep, Login, Sealed, SendError, Socket, Ws};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use zeroize::Zeroizing;

/// The longest a test waits on one event: a hang guard, never a budget.
const HANG: Duration = Duration::from_secs(60);

const HANDSHAKE: &str = concat!(
    env!("TAJI_CHECKOUT"),
    "/substrate/taji-brokerage/tests/egress/handshake.txt"
);

fn grant<'a>(record: &'a str, key: &str, secret: &str, hosts: &'a [&'a str]) -> Grant<'a> {
    Grant {
        plugin: "alpaca",
        record,
        identity: &["key"],
        fields: vec![
            ("key", Zeroizing::new(key.to_owned())),
            ("secret", Zeroizing::new(secret.to_owned())),
        ],
        hosts,
        reveal: &[],
    }
}

fn refused<T>(result: Result<T, SendError>) -> String {
    match result {
        Err(SendError::Refused(why)) => why,
        Err(e) => panic!("not a refusal: {e}"),
        Ok(_) => panic!("sent"),
    }
}

async fn dial(login: &Login, url: impl IntoClientRequest + Unpin) -> Socket {
    match login.dial(url, None).await {
        Ok(socket) => socket,
        Err(e) => panic!("dial: {e}"),
    }
}

async fn heard(ws: &mut Ws) -> Message {
    ws.next().await.expect("a frame").expect("a readable frame")
}

/// What the upstream said before it answered a ping: it reads in order, so
/// anything it sent for the frames heard so far comes ahead of the pong.
async fn said_before_pong(ws: &mut Ws) -> Vec<Message> {
    ws.send(Message::Ping(Default::default()))
        .await
        .expect("sent");
    let mut said = Vec::new();
    loop {
        match heard(ws).await {
            Message::Pong(_) => return said,
            other => said.push(other),
        }
    }
}

fn bearer(login: &Login, field: &str) -> String {
    format!("Bearer {}", login.secret(field))
}

#[tokio::test]
async fn a_refused_host_reaches_nothing() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let egress = Egress::new();
    let login = egress.admit(grant(
        "alpaca_paper",
        "k-TEST",
        "s-TEST",
        &["api.example.test"],
    ));
    let rb = reqwest::Client::new()
        .get(format!("{}/v2/account", up.http()))
        .header("authorization", bearer(&login, "key"));
    let why = refused(login.send(rb).await);
    assert!(why.contains("alpaca") && why.contains("127.0.0.1"), "{why}");
    assert!(up.sent().await.is_empty());
}

#[tokio::test]
async fn a_frame_on_a_socket_dialled_elsewhere_is_refused() {
    let up = Upstream::start().await;
    up.say(vec![Message::text("hello"), Message::text("ack")])
        .await;
    let egress = Egress::new();
    let login = egress.admit(grant(
        "alpaca_paper",
        "k-TEST",
        "s-TEST",
        &["api.example.test"],
    ));
    let mut socket = dial(&login, up.ws()).await;
    assert_eq!(heard(socket.ws()).await, Message::text("hello"));
    let frame = Frame::Text(format!("auth {}", login.secret("key")));
    let why = refused(socket.authenticate(frame).await);
    assert!(why.contains("alpaca") && why.contains("127.0.0.1"), "{why}");
    socket
        .ws()
        .send(Message::text("probe"))
        .await
        .expect("probe sent");
    assert_eq!(heard(socket.ws()).await, Message::text("ack"));
    let sent = up.sent().await;
    assert!(
        matches!(sent.as_slice(), [Sent::Handshake { .. }, Sent::Frame { binary: false, payload }] if payload == b"probe"),
        "only the handshake and the probe arrived"
    );
}

#[tokio::test]
async fn a_marker_over_plain_http_to_a_granted_name_is_refused() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let at: std::net::SocketAddr = up.http().replace("http://", "").parse().unwrap();
    let egress = Egress::new();
    let login = egress.admit(grant(
        "alpaca_paper",
        "k-TEST",
        "s-TEST",
        &["api.example.test"],
    ));
    // The name resolves to `up`, so a swap that went through would be heard there.
    let client = reqwest::Client::builder()
        .resolve("api.example.test", at)
        .build()
        .unwrap();
    let rb = client
        .get(format!("http://api.example.test:{}/v2/account", at.port()))
        .header("authorization", bearer(&login, "key"));
    let why = refused(login.send(rb).await);
    assert!(
        why.contains("alpaca") && why.contains("api.example.test"),
        "{why}"
    );
    assert!(up.sent().await.is_empty());
}

#[tokio::test]
async fn a_marker_over_plain_ws_to_a_granted_name_is_refused() {
    let up = Upstream::start().await;
    up.say(vec![Message::text("hello"), Message::text("ack")])
        .await;
    let egress = Egress::new();
    let login = egress.admit(grant(
        "alpaca_paper",
        "k-TEST",
        "s-TEST",
        &["feed.example.invalid"],
    ));
    let at = up.ws().replace("ws://", "");
    let stream = || tokio::net::TcpStream::connect(at.clone());
    let query = format!(
        "ws://feed.example.invalid/stocks?token={}",
        login.secret("key")
    );
    let dialled = login
        .dial_on(query, stream().await.unwrap(), None, None)
        .await;
    assert!(refused(dialled).contains("feed.example.invalid"));
    let mut socket = match login
        .dial_on(
            "ws://feed.example.invalid/stocks",
            stream().await.unwrap(),
            None,
            None,
        )
        .await
    {
        Ok(socket) => socket,
        Err(e) => panic!("dial_on: {e}"),
    };
    assert_eq!(heard(socket.ws()).await, Message::text("hello"));
    let frame = Frame::Text(format!("auth {}", login.secret("key")));
    assert!(refused(socket.authenticate(frame).await).contains("feed.example.invalid"));
    let sent = up.sent().await;
    assert!(
        matches!(sent.as_slice(), [Sent::Handshake { target, .. }] if target == "/stocks"),
        "only the unkeyed handshake arrived"
    );
}

/// Two logins in one table, both granted 127.0.0.1: `alpaca`'s and `massive`'s.
fn two_logins(egress: &Egress) -> (Login, Login) {
    let a = egress.admit(grant(
        "alpaca_paper",
        "k-TEST-A",
        "s-TEST-A",
        &["127.0.0.1"],
    ));
    let b = egress.admit(Grant {
        plugin: "massive",
        record: "massive",
        identity: &["key"],
        fields: vec![("key", Zeroizing::new("k-TEST-B".to_owned()))],
        hosts: &["127.0.0.1"],
        reveal: &[],
    });
    (a, b)
}

#[tokio::test]
async fn a_login_cannot_send_anothers_marker() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let (a, b) = two_logins(&Egress::new());
    let rb = reqwest::Client::new()
        .get(format!("{}/v2/account", up.http()))
        .header("authorization", bearer(&b, "key"));
    let why = refused(a.send(rb).await);
    assert!(!why.contains("k-TEST-B"), "{why}");
    assert!(up.sent().await.is_empty());
}

#[tokio::test]
async fn a_socket_authenticates_only_its_own_login() {
    let up = Upstream::start().await;
    up.say(vec![Message::text("hello"), Message::text("ack")])
        .await;
    let (a, b) = two_logins(&Egress::new());
    let mut socket = dial(&a, up.ws()).await;
    assert_eq!(heard(socket.ws()).await, Message::text("hello"));
    let why = refused(
        socket
            .authenticate(Frame::Text(format!("auth {}", b.secret("key"))))
            .await,
    );
    assert!(!why.contains("k-TEST-B"), "{why}");
    socket
        .authenticate(Frame::Text(format!("auth {}", a.secret("key"))))
        .await
        .expect("its own login's frame");
    assert_eq!(heard(socket.ws()).await, Message::text("ack"));
    let sent = up.sent().await;
    assert!(
        matches!(sent.as_slice(), [Sent::Handshake { .. }, Sent::Frame { binary: false, payload }] if payload == b"auth k-TEST-A"),
        "only the handshake and its own login's frame arrived"
    );
}

#[tokio::test]
async fn a_marker_where_nothing_is_replaced_is_refused() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let (_, login) = fixed("massive", &["key"], &[("key", "k-TEST")]);
    let marker = login.secret("key");
    let client = reqwest::Client::new();
    let base = up.http();
    let mut binary = vec![0xff];
    binary.extend(marker.to_string().bytes());
    let asks = [
        ("the path", client.get(format!("{base}/v1/{marker}"))),
        (
            "a body that is not text",
            client.post(format!("{base}/v1/quote")).body(binary),
        ),
        (
            "the header name",
            client
                .get(format!("{base}/v1/quote"))
                .header(marker.to_string(), "1"),
        ),
    ];
    for (place, rb) in asks {
        assert_eq!(
            refused(login.send(rb).await),
            format!("massive: a secret in {place}")
        );
    }
    let socket = login.dial(format!("{}/{marker}", up.ws()), None).await;
    assert_eq!(refused(socket), "massive: a secret in the path");
    assert!(up.sent().await.is_empty());
}

#[tokio::test]
async fn a_wire_error_names_no_url() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let port = closed.local_addr().expect("a bound address").port();
    drop(closed);
    let (_, login) = fixed("massive", &["key"], &[("key", "k-TEST")]);
    let rb = reqwest::Client::new().get(format!("http://127.0.0.1:{port}/v3/quote?apiKey=k-TEST"));
    match login.send(rb).await {
        Err(e @ SendError::Wire(_)) => {
            let shown = format!("{e} {e:?}");
            assert!(!shown.contains("k-TEST"), "{shown}");
        }
        Err(e) => panic!("not a wire error: {e}"),
        Ok(_) => panic!("a closed port answered"),
    }
}

#[tokio::test]
async fn a_header_marker_is_sent_as_its_value() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let (_, login) = fixed("massive", &["key"], &[("key", "k-TEST")]);
    let rb = reqwest::Client::new()
        .get(format!("{}/v3/quote?ticker=AAPL", up.http()))
        .header("authorization", bearer(&login, "key"));
    let response = login.send(rb).await.expect("sent");
    assert_eq!(response.status(), 200);
    let sent = up.sent().await;
    let [
        Sent::Http {
            method,
            target,
            headers,
            ..
        },
    ] = sent.as_slice()
    else {
        panic!("one request");
    };
    assert_eq!(
        (method.as_str(), target.as_str()),
        ("GET", "/v3/quote?ticker=AAPL")
    );
    assert_eq!(headers["authorization"], "Bearer k-TEST");
}

/// Sends `frame` after the upstream's hello and returns what it heard.
async fn one_frame(login: &Login, frame: Frame) -> Sent {
    let up = Upstream::start().await;
    up.say(vec![Message::text("hello"), Message::text("ack")])
        .await;
    let mut socket = dial(login, up.ws()).await;
    assert_eq!(heard(socket.ws()).await, Message::text("hello"));
    socket.authenticate(frame).await.expect("authenticated");
    assert_eq!(heard(socket.ws()).await, Message::text("ack"));
    up.sent().await.pop().expect("the frame")
}

#[tokio::test]
async fn a_text_frame_is_replaced_raw() {
    let (_, login) = fixed("massive", &["key"], &[("key", r#"k-"TEST\"#)]);
    let frame = Frame::Text(format!(
        r#"{{"action":"auth","params":"{}"}}"#,
        login.secret("key")
    ));
    let sent = one_frame(&login, frame).await;
    assert!(
        sent == Sent::Frame {
            binary: false,
            payload: br#"{"action":"auth","params":"k-"TEST\"}"#.to_vec()
        }
    );
}

#[tokio::test]
async fn a_json_frame_escapes_each_value() {
    let secret = r#"s-"TEST\"#;
    let (_, login) = fixed("alpaca", &["key"], &[("key", "k-TEST"), ("secret", secret)]);
    let frame =
        json!({"action": "auth", "key": login.secret("key"), "secret": login.secret("secret")});
    let sent = one_frame(&login, Frame::Json(frame.to_string())).await;
    let want = json!({"action": "auth", "key": "k-TEST", "secret": secret}).to_string();
    assert!(
        sent == Sent::Frame {
            binary: false,
            payload: want.into_bytes()
        }
    );
}

#[tokio::test]
async fn a_msgpack_frame_reencodes_to_the_values_bytes() {
    use rmpv::Value;
    let (_, login) = fixed(
        "alpaca",
        &["key"],
        &[("key", "k-TEST"), ("secret", "s-TEST")],
    );
    let auth = |key: String, secret: String| {
        Value::Map(vec![
            ("action".into(), "auth".into()),
            ("key".into(), key.into()),
            ("n".into(), Value::from(300)),
            ("raw".into(), Value::Binary(vec![0, 1, 0xff])),
            (
                "inner".into(),
                Value::Map(vec![
                    ("secret".into(), secret.into()),
                    ("neg".into(), Value::from(-5)),
                ]),
            ),
        ])
    };
    let encode = |v: &Value| {
        let mut out = Vec::new();
        rmpv::encode::write_value(&mut out, v).expect("encoded");
        out
    };
    let frame = encode(&auth(
        login.secret("key").to_string(),
        login.secret("secret").to_string(),
    ));
    let want = encode(&auth("k-TEST".into(), "s-TEST".into()));
    let sent = one_frame(&login, Frame::Msgpack(frame)).await;
    assert!(
        sent == Sent::Frame {
            binary: true,
            payload: want
        }
    );
}

#[tokio::test]
async fn equal_identity_is_one_login_and_another_identity_is_another() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let egress = Egress::new();
    let paper = egress.admit(grant(
        "alpaca_paper",
        "k-TEST-1",
        "s-TEST-1",
        &["api.example.test"],
    ));
    let live = egress.admit(grant("alpaca_live", "k-TEST-1", "s-TEST-2", &["127.0.0.1"]));
    let other = egress.admit(grant(
        "alpaca_other",
        "k-TEST-2",
        "s-TEST-3",
        &["127.0.0.1"],
    ));
    assert_eq!(paper.id(), live.id());
    assert_ne!(paper.id(), other.id());
    let id = paper.id().to_string();
    let hex = id.strip_prefix("alpaca.").expect("the plugin id first");
    assert!(
        hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
        "{id}"
    );
    assert_eq!(paper.label(), "ST-1");
    let looked_up = egress.login("alpaca", "alpaca_paper").expect("admitted");
    assert_eq!(looked_up.id(), paper.id());
    // The second admit replaced the values and unioned the hosts.
    let rb = reqwest::Client::new()
        .get(format!("{}/v2/account", up.http()))
        .header("apca-api-secret-key", paper.secret("secret").to_string());
    paper.send(rb).await.expect("sent");
    let sent = up.sent().await;
    let [Sent::Http { headers, .. }] = sent.as_slice() else {
        panic!("one request");
    };
    assert_eq!(headers["apca-api-secret-key"], "s-TEST-2");
}

/// The one request `login` sends to `up` with its key as a bearer, and the
/// value that arrived.
async fn bearer_heard(up: &Upstream, login: &Login) -> String {
    up.answer(200, "{}").await;
    let rb = reqwest::Client::new()
        .get(format!("{}/v3/quote", up.http()))
        .header("authorization", bearer(login, "key"));
    login.send(rb).await.expect("sent");
    let sent = up.sent().await;
    let Some(Sent::Http { headers, .. }) = sent.last() else {
        panic!("a request");
    };
    headers["authorization"].clone()
}

#[tokio::test]
async fn a_forgotten_login_still_sends_for_the_holder_it_has() {
    let up = Upstream::start().await;
    let (egress, login) = fixed("massive", &["key"], &[("key", "k-TEST")]);
    egress.forget("massive", "massive");
    assert!(egress.login("massive", "massive").is_none());
    assert_eq!(bearer_heard(&up, &login).await, "Bearer k-TEST");
}

/// A Massive-shaped data key under `record`, granted 127.0.0.1.
fn data_key<'a>(record: &'a str, key: &str) -> Grant<'a> {
    Grant {
        plugin: "massive",
        record,
        identity: &["key"],
        fields: vec![("key", Zeroizing::new(key.to_owned()))],
        hosts: &["127.0.0.1"],
        reveal: &[],
    }
}

#[tokio::test]
async fn a_repointed_record_leaves_the_old_holder_sending() {
    let up = Upstream::start().await;
    let (egress, old) = fixed("massive", &["key"], &[("key", "k-TEST-1")]);
    let new = egress.admit(data_key("massive", "k-TEST-2"));
    assert_ne!(new.id(), old.id());
    let looked_up = egress.login("massive", "massive").expect("re-pointed");
    assert_eq!(looked_up.id(), new.id());
    assert_eq!(bearer_heard(&up, &old).await, "Bearer k-TEST-1");
    assert_eq!(bearer_heard(&up, &new).await, "Bearer k-TEST-2");
}

#[tokio::test]
async fn a_login_no_one_holds_or_names_leaves_the_table() {
    let (egress, login) = fixed("massive", &["key"], &[("key", "k-TEST")]);
    let first = login.id().clone();
    let clone = login.clone();
    egress.forget("massive", "massive");
    drop(login);
    let held = egress.admit(data_key("massive-2", "k-TEST"));
    assert_eq!(held.id(), &first, "a clone still holds it");
    egress.forget("massive", "massive-2");
    drop((clone, held));
    let again = egress.admit(data_key("massive", "k-TEST"));
    assert_ne!(again.id(), &first, "its entry left with the last holder");
}

/// A Databento-shaped data key under `record`, its key a declared reveal.
fn revealed<'a>(record: &'a str, key: &str) -> Grant<'a> {
    Grant {
        plugin: "databento",
        reveal: &["key"],
        ..data_key(record, key)
    }
}

#[test]
fn a_declared_field_is_revealed_to_its_login() {
    let egress = Egress::new();
    let login = egress.admit(revealed("databento", "db-TEST"));
    assert_eq!(login.reveal("key").expect("declared").as_str(), "db-TEST");
    // A re-admit that declares nothing keeps what an earlier grant declared.
    let again = egress.admit(Grant {
        plugin: "databento",
        ..data_key("check", "db-TEST")
    });
    assert_eq!(again.id(), login.id());
    assert_eq!(again.reveal("key").expect("unioned").as_str(), "db-TEST");
    let unvalued = egress.admit(Grant {
        reveal: &["key", "token"],
        ..revealed("other", "db-TEST-2")
    });
    assert_eq!(
        refused(unvalued.reveal("token")),
        "databento: a secret with no value yet"
    );
}

#[test]
fn an_undeclared_field_is_not_revealed() {
    let egress = Egress::new();
    let login = egress.admit(Grant {
        plugin: "databento",
        ..data_key("databento", "db-TEST")
    });
    assert_eq!(
        refused(login.reveal("key")),
        "databento: key is not a declared reveal"
    );
    let declared = egress.admit(revealed("other", "db-TEST-2"));
    assert_eq!(
        refused(declared.reveal("secret")),
        "databento: secret is not a declared reveal"
    );
}

#[test]
fn a_held_value_outside_the_declared_reveal_is_not_revealed() {
    let login = Egress::new().admit(Grant {
        plugin: "databento",
        fields: vec![
            ("key", Zeroizing::new("db-TEST".to_owned())),
            ("secret", Zeroizing::new("s-TEST".to_owned())),
        ],
        ..revealed("databento", "db-TEST")
    });
    assert_eq!(login.reveal("key").expect("declared").as_str(), "db-TEST");
    assert_eq!(
        refused(login.reveal("secret")),
        "databento: secret is not a declared reveal"
    );
}

#[test]
fn a_readmit_that_declares_a_reveal_widens_the_held_login() {
    let egress = Egress::new();
    let held = egress.admit(Grant {
        plugin: "databento",
        ..data_key("databento", "db-TEST")
    });
    assert_eq!(
        refused(held.reveal("key")),
        "databento: key is not a declared reveal"
    );
    let again = egress.admit(revealed("databento", "db-TEST"));
    assert_eq!(again.id(), held.id());
    assert_eq!(held.reveal("key").expect("widened").as_str(), "db-TEST");
}

#[tokio::test]
async fn no_value_is_printed() {
    let value = "k-TEST-SECRET";
    let egress = Egress::new();
    let login = egress.admit(grant("alpaca_paper", value, value, &["api.example.test"]));
    let secret = login.secret("key");
    let marker = secret.to_string();
    let hex = marker.strip_prefix("taji-ref-").expect("a marker");
    assert!(
        hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "{marker}"
    );
    assert_eq!(format!("{secret:?}"), marker);
    assert_eq!(
        serde_json::to_string(&secret).expect("serialized"),
        format!("\"{marker}\"")
    );
    let up = Upstream::start().await;
    let rb = reqwest::Client::new()
        .get(up.http())
        .header("authorization", marker);
    let refusal = login.send(rb).await.expect_err("refused");
    assert!(matches!(refusal, SendError::Refused(_)), "{refusal}");
    let shown = [
        format!("{login:?}"),
        format!("{secret} {secret:?}"),
        format!("{egress:?}"),
        format!("{refusal} {refusal:?}"),
    ];
    for text in &shown {
        assert!(!text.contains(value), "{text}");
    }
    assert!(
        shown[0].contains(&login.id().to_string()) && shown[0].contains("CRET"),
        "{}",
        shown[0]
    );
}

#[tokio::test]
async fn the_canonical_handshake_is_the_same_twice() {
    let (_, login) = fixed("massive", &["key"], &[("key", "k-TEST")]);
    for _ in 0..2 {
        let up = Upstream::start().await;
        let mut req = format!("{}/stocks", up.ws())
            .into_client_request()
            .expect("a request");
        let header = HeaderValue::from_str(&bearer(&login, "key")).expect("a header");
        req.headers_mut().insert("authorization", header);
        dial(&login, req).await;
        golden(HANDSHAKE, &up.sent().await);
    }
}

#[test]
#[ignore = "run by golden_writes_only_under_egress_record as a child process"]
fn golden_child() {
    let path = std::env::var("EGRESS_CHILD_PATH").expect("EGRESS_CHILD_PATH");
    golden(
        &path,
        &[Sent::Frame {
            binary: false,
            payload: b"hello".to_vec(),
        }],
    );
}

#[test]
fn golden_writes_only_under_egress_record() {
    let path = format!(
        "{}/egress-golden-{}.txt",
        env!("CARGO_TARGET_TMPDIR"),
        std::process::id()
    );
    let child = |record: bool| {
        let mut cmd = Command::new(std::env::current_exe().expect("this test binary"));
        cmd.args(["golden_child", "--exact", "--ignored"])
            .env("EGRESS_CHILD_PATH", &path)
            .env_remove("EGRESS_RECORD");
        if record {
            cmd.env("EGRESS_RECORD", "1");
        }
        cmd.output().expect("the child ran").status.success()
    };
    let _ = std::fs::remove_file(&path);
    assert!(!child(false), "a missing golden fails");
    assert!(!std::path::Path::new(&path).exists(), "and is not written");
    assert!(child(true), "recording writes");
    assert_eq!(
        std::fs::read_to_string(&path).expect("written"),
        "frame hello\n\n"
    );
    assert!(child(false), "the recorded golden matches");
    std::fs::remove_file(&path).expect("removed");
}

#[tokio::test]
async fn upstream_says_one_frame_per_frame_heard() {
    let up = Upstream::start().await;
    up.say(vec![
        Message::text("a"),
        Message::text("b"),
        Message::text("c"),
    ])
    .await;
    let (mut ws, _) = tokio_tungstenite::connect_async(up.ws())
        .await
        .expect("connected");
    assert_eq!(heard(&mut ws).await, Message::text("a"));
    assert_eq!(said_before_pong(&mut ws).await, [], "one frame at accept");
    for (said, answer) in [("x", "b"), ("y", "c")] {
        ws.send(Message::text(said)).await.expect("sent");
        assert_eq!(heard(&mut ws).await, Message::text(answer));
    }
    ws.send(Message::text("z")).await.expect("sent");
    assert_eq!(said_before_pong(&mut ws).await, [], "the script is spent");
    let frames: Vec<_> = up
        .sent()
        .await
        .into_iter()
        .filter_map(|s| match s {
            Sent::Frame { payload, .. } => Some(payload),
            _ => None,
        })
        .collect();
    assert_eq!(frames, [b"x", b"y", b"z"]);
}

/// The one request `up` heard.
async fn one_request(up: &Upstream) -> (String, BTreeMap<String, String>, Vec<u8>) {
    let sent = up.sent().await;
    let [
        Sent::Http {
            target,
            headers,
            body,
            ..
        },
    ] = sent.as_slice()
    else {
        panic!("one request");
    };
    (target.clone(), headers.clone(), body.clone())
}

#[tokio::test]
async fn a_query_marker_is_form_encoded_in_place() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let (_, login) = fixed("fred", &["key"], &[("key", "k TEST&=/+é")]);
    let url = format!(
        "{}/fred/series?a=x%20y&api_key={}&b=2",
        up.http(),
        login.secret("key")
    );
    login
        .send(reqwest::Client::new().get(url))
        .await
        .expect("sent");
    let (target, _, _) = one_request(&up).await;
    assert_eq!(
        target,
        "/fred/series?a=x%20y&api_key=k+TEST%26%3D%2F%2B%C3%A9&b=2"
    );
}

#[tokio::test]
async fn a_basic_header_is_replaced_inside_its_base64() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let (_, login) = fixed(
        "schwab",
        &["client_id"],
        &[("client_id", "c-TEST"), ("client_secret", "s-TEST")],
    );
    let rb = reqwest::Client::new()
        .post(format!("{}/v1/oauth/token", up.http()))
        .basic_auth(
            login.secret("client_id"),
            Some(login.secret("client_secret")),
        );
    login.send(rb).await.expect("sent");
    let (_, headers, _) = one_request(&up).await;
    assert_eq!(
        headers["authorization"],
        format!("Basic {}", STANDARD.encode("c-TEST:s-TEST"))
    );
}

#[tokio::test]
async fn a_userinfo_marker_is_replaced_inside_basic() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let (_, login) = fixed("schwab", &["client_id"], &[("client_id", "c-TEST")]);
    let url = up.http().replacen(
        "http://",
        &format!("http://user:{}@", login.secret("client_id")),
        1,
    );
    login
        .send(reqwest::Client::new().get(format!("{url}/v1/accounts")))
        .await
        .expect("sent");
    let (target, headers, _) = one_request(&up).await;
    assert_eq!(target, "/v1/accounts");
    assert_eq!(
        headers["authorization"],
        format!("Basic {}", STANDARD.encode("user:c-TEST"))
    );
}

#[tokio::test]
async fn a_json_body_escapes_the_value() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let secret = r#"s-"TEST\"#;
    let (_, login) = fixed(
        "tradovate",
        &["name"],
        &[("name", "n-TEST"), ("password", secret)],
    );
    let body = json!({"name": login.secret("name"), "password": login.secret("password")});
    let rb = reqwest::Client::new()
        .post(format!("{}/v1/auth/accesstokenrequest", up.http()))
        .header(CONTENT_TYPE, "application/json; charset=utf-8")
        .body(body.to_string());
    login.send(rb).await.expect("sent");
    let (_, headers, body) = one_request(&up).await;
    let want = json!({"name": "n-TEST", "password": secret}).to_string();
    assert_eq!(String::from_utf8(body).expect("text"), want);
    assert_eq!(headers["content-length"], want.len().to_string());
}

#[tokio::test]
async fn a_form_body_encodes_the_value() {
    let up = Upstream::start().await;
    up.answer(200, "{}").await;
    let (_, login) = fixed(
        "tradestation",
        &["client_id"],
        &[("client_id", "c-TEST"), ("refresh_token", "r TEST&=+")],
    );
    let body = format!(
        "grant_type=refresh_token&refresh_token={}&client_id={}",
        login.secret("refresh_token"),
        login.secret("client_id")
    );
    let rb = reqwest::Client::new()
        .post(format!("{}/oauth/token", up.http()))
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body);
    login.send(rb).await.expect("sent");
    let (_, _, body) = one_request(&up).await;
    assert_eq!(
        body,
        b"grant_type=refresh_token&refresh_token=r+TEST%26%3D%2B&client_id=c-TEST"
    );
}

#[tokio::test]
async fn a_subprotocol_marker_is_dialled_as_its_value() {
    let up = Upstream::start().await;
    let (_, login) = fixed("robinhood-agentic", &["access"], &[("access", "a-TEST")]);
    let mut req = up.ws().into_client_request().expect("a request");
    let offer =
        HeaderValue::from_str(&format!("bearer, {}", login.secret("access"))).expect("a header");
    req.headers_mut().insert("sec-websocket-protocol", offer);
    dial(&login, req).await;
    let sent = up.sent().await;
    let [Sent::Handshake { headers, .. }] = sent.as_slice() else {
        panic!("one handshake");
    };
    assert_eq!(headers["sec-websocket-protocol"], "bearer, a-TEST");
}

#[tokio::test]
async fn a_marker_in_a_socket_query_reaches_the_vendor_form_encoded() {
    let up = Upstream::start().await;
    let (_, login) = fixed("massive", &["key"], &[("key", "k TEST&=/+é")]);
    let url = format!(
        "{}/stocks?a=x%20y&token={}&b=2",
        up.ws(),
        login.secret("key")
    );
    dial(&login, url).await;
    let sent = up.sent().await;
    let [Sent::Handshake { target, .. }] = sent.as_slice() else {
        panic!("one handshake");
    };
    assert_eq!(target, "/stocks?a=x%20y&token=k+TEST%26%3D%2F%2B%C3%A9&b=2");
}

#[tokio::test]
async fn a_socket_dialled_on_a_given_connection_resolves_nothing() {
    let up = Upstream::start().await;
    let (_, login) = fixed("massive", &["key"], &[("key", "k-TEST")]);
    let at = up.ws().replace("ws://", "");
    let stream = tokio::net::TcpStream::connect(at)
        .await
        .expect("a loopback connection");
    // `.invalid` never resolves (RFC 6761): only the given connection reaches `up`.
    let dialled = login
        .dial_on("ws://feed.example.invalid/stocks", stream, None, None)
        .await;
    if let Err(e) = dialled {
        panic!("dial_on: {e}");
    }
    let sent = up.sent().await;
    let [Sent::Handshake { target, headers }] = sent.as_slice() else {
        panic!("one handshake");
    };
    assert_eq!(
        (target.as_str(), headers["host"].as_str()),
        ("/stocks", "feed.example.invalid")
    );
}

#[test]
fn redact_part_equals_redact_at_every_split() {
    // `k-ab` is a prefix of `k-abcd`, and `bc` lies inside it.
    let (_, login) = fixed("p", &["a"], &[("a", "k-ab"), ("b", "k-abcd"), ("c", "bc")]);
    let (a, b, c) = (login.secret("a"), login.secret("b"), login.secret("c"));
    let body = b"x k-abcd y k-ab z bc k-abc k-a k-ab";
    let whole = login.redact(body);
    assert_eq!(
        String::from_utf8(whole.clone()).expect("text"),
        format!("x {b} y {a} z {c} {a}c k-a {a}")
    );
    let streamed = |parts: &[&[u8]]| {
        let mut carry = Vec::new();
        let mut out = Vec::new();
        for part in parts {
            out.extend(login.redact_part(&mut carry, part));
            assert!(carry.len() < "k-abcd".len(), "carry {carry:?}");
        }
        out.extend(login.redact(&carry));
        out
    };
    for at in 0..=body.len() {
        let (head, tail) = body.split_at(at);
        assert_eq!(streamed(&[head, tail]), whole, "split at {at}");
    }
    let bytes: Vec<&[u8]> = body.chunks(1).collect();
    assert_eq!(streamed(&bytes), whole, "a byte at a time");
}

#[tokio::test]
async fn a_redirect_is_the_clients_to_refuse() {
    let first = Upstream::start().await;
    let second = Upstream::start().await;
    second.answer(200, "{}").await;
    first
        .redirect(302, &format!("{}/landed", second.http()))
        .await;
    let (_, login) = fixed("alpaca", &["key"], &[("key", "k-TEST")]);
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("a client");
    let rb = client
        .get(format!("{}/v2/account", first.http()))
        .header("apca-api-key-id", login.secret("key").to_string());
    let response = login.send(rb).await.expect("sent");
    assert_eq!(response.status(), 302);
    assert_eq!(first.sent().await.len(), 1);
    assert!(second.sent().await.is_empty());
}

/// A plugin, a record and its fields.
type Write = (String, String, BTreeMap<String, String>);

/// A vault locked for its first `locked` writes; records each write it takes,
/// and the `was` of the last.
#[derive(Default)]
struct Vault {
    locked: usize,
    tries: AtomicUsize,
    written: Mutex<Vec<Write>>,
    was: Mutex<Vec<(String, String)>>,
}

impl Keep for Vault {
    fn keep(
        &self,
        plugin: &str,
        record: &str,
        fields: &[(String, Zeroizing<String>)],
        was: &[(String, Zeroizing<String>)],
    ) -> bool {
        if self.tries.fetch_add(1, Ordering::SeqCst) < self.locked {
            return false;
        }
        *self.was.lock().expect("unpoisoned") = was
            .iter()
            .map(|(name, value)| (name.clone(), value.to_string()))
            .collect();
        let fields = fields
            .iter()
            .map(|(name, value)| (name.clone(), value.to_string()))
            .collect();
        self.written.lock().expect("unpoisoned").push((
            plugin.to_owned(),
            record.to_owned(),
            fields,
        ));
        true
    }
}

impl Vault {
    fn written(&self) -> Vec<Write> {
        self.written.lock().expect("unpoisoned").clone()
    }
}

const TOKENS: &str = r#"{"access_token":"a-TEST-2","refresh_token":"r-TEST-2","expires_in":1200}"#;
const SEALED: &[&str] = &["/access_token", "/refresh_token", "/id_token"];

/// A TradeStation-shaped sign-in: a client id and the refresh token `refresh`.
fn sign_in(refresh: &str) -> Grant<'static> {
    Grant {
        plugin: "tradestation",
        record: "tradestation_live",
        identity: &["client_id", "refresh_token"],
        fields: vec![
            ("client_id", Zeroizing::new("c-TEST".to_owned())),
            ("refresh_token", Zeroizing::new(refresh.to_owned())),
        ],
        hosts: &["127.0.0.1"],
        reveal: &[],
    }
}

/// `sign_in("r-TEST-1")` admitted into a table that keeps through `vault`.
fn signed_in(vault: Arc<Vault>) -> (Egress, Login) {
    let egress = Egress::keeping(vault);
    let login = egress.admit(sign_in("r-TEST-1"));
    (egress, login)
}

/// A refresh `up` answers with `answer`, sealed by `login`.
async fn seal_answer(up: &Upstream, login: &Login, answer: &str) -> Sealed {
    up.answer(200, answer).await;
    let rb = reqwest::Client::new().post(format!("{}/oauth/token", up.http()));
    let response = login.send(rb).await.expect("sent");
    login.seal(response, SEALED).await.expect("sealed")
}

/// A TradeStation-shaped login on `vault`, and the answer to its refresh.
async fn refreshed(vault: Arc<Vault>) -> (Upstream, Egress, Login, reqwest::Response) {
    let up = Upstream::start().await;
    up.answer(200, TOKENS).await;
    up.answer(200, "{}").await;
    let (egress, login) = signed_in(vault);
    let rb = reqwest::Client::new().post(format!("{}/oauth/token", up.http()));
    let response = login.send(rb).await.expect("sent");
    (up, egress, login, response)
}

/// The values `login`'s access and refresh tokens are sent as.
async fn tokens_heard(up: &Upstream, login: &Login) -> (String, String) {
    up.answer(200, "{}").await;
    let rb = reqwest::Client::new()
        .get(format!("{}/v3/brokerage/accounts", up.http()))
        .header("authorization", bearer(login, "access_token"))
        .header("x-refresh", login.secret("refresh_token").to_string());
    login.send(rb).await.expect("sent");
    let sent = up.sent().await;
    let Some(Sent::Http { headers, .. }) = sent.last() else {
        panic!("a request");
    };
    (
        headers["authorization"].clone(),
        headers["x-refresh"].clone(),
    )
}

fn named(fields: &[(&str, bool)]) -> Vec<(String, bool)> {
    fields
        .iter()
        .map(|(name, changed)| ((*name).to_owned(), *changed))
        .collect()
}

#[tokio::test]
async fn a_seal_while_locked_is_kept_at_the_flush() {
    let vault = Arc::new(Vault {
        locked: 1,
        ..Vault::default()
    });
    let (_up, egress, login, response) = refreshed(vault.clone()).await;
    login.seal(response, SEALED).await.expect("sealed");
    assert!(vault.written().is_empty(), "locked: nothing written");
    egress.flush();
    let written = vault.written();
    let [(plugin, record, fields)] = written.as_slice() else {
        panic!("one write, at the flush");
    };
    assert_eq!(
        (plugin.as_str(), record.as_str()),
        ("tradestation", "tradestation_live")
    );
    assert_eq!(fields["refresh_token"], "r-TEST-2");
    assert!(
        !fields.contains_key("access_token"),
        "a field the login was not admitted with is not kept"
    );
    egress.flush();
    assert_eq!(
        vault.written().len(),
        1,
        "a clean login is not written again"
    );
}

#[tokio::test]
async fn a_sealed_field_is_not_in_the_answer() {
    let (up, _, login, response) = refreshed(Arc::default()).await;
    let Sealed { status, body, .. } = login.seal(response, SEALED).await.expect("sealed");
    assert_eq!(status, 200);
    assert_eq!(body, json!({"expires_in": 1200}));
    let rb = reqwest::Client::new()
        .get(format!("{}/v3/brokerage/accounts", up.http()))
        .header("authorization", bearer(&login, "access_token"));
    login.send(rb).await.expect("sent");
    let sent = up.sent().await;
    let Some(Sent::Http { headers, .. }) = sent.last() else {
        panic!("the second request");
    };
    assert_eq!(headers["authorization"], "Bearer a-TEST-2");
}

#[tokio::test]
async fn a_pointer_that_names_no_field_is_refused() {
    let (_up, _, login, response) = refreshed(Arc::default()).await;
    let why = refused(login.seal(response, &["access_token"]).await);
    assert!(
        why.ends_with(r#""access_token" is not a JSON pointer to a field"#),
        "{why}"
    );
}

#[tokio::test]
async fn a_seal_unlocked_is_kept_at_once() {
    let vault = Arc::new(Vault::default());
    let (_up, egress, login, response) = refreshed(vault.clone()).await;
    login.seal(response, SEALED).await.expect("sealed");
    assert_eq!(vault.written().len(), 1);
    egress.flush();
    assert_eq!(vault.written().len(), 1);
}

/// `Keep` is handed every value a seal replaced in an admitted field, oldest
/// first, beside the fields.
#[tokio::test]
async fn keep_is_handed_the_values_a_seal_replaced() {
    let up = Upstream::start().await;
    let vault = Arc::new(Vault::default());
    let egress = Egress::keeping(vault.clone());
    let login = egress.admit(sign_in("r-TEST-0"));
    seal_answer(
        &up,
        &login,
        r#"{"access_token":"a-TEST-1","refresh_token":"r-TEST-1"}"#,
    )
    .await;
    seal_answer(
        &up,
        &login,
        r#"{"access_token":"a-TEST-2","refresh_token":"r-TEST-2"}"#,
    )
    .await;
    assert_eq!(refreshes(&vault), ["r-TEST-1", "r-TEST-2"]);
    let was = vault.was.lock().expect("unpoisoned").clone();
    let replaced = |value: &str| ("refresh_token".to_owned(), value.to_owned());
    assert_eq!(was, [replaced("r-TEST-0"), replaced("r-TEST-1")]);
}

#[tokio::test]
async fn a_rotated_identity_is_still_the_same_login() {
    let (_up, egress, login, response) = refreshed(Arc::default()).await;
    login.seal(response, SEALED).await.expect("sealed");
    let again = egress.admit(sign_in("r-TEST-2"));
    assert_eq!(again.id(), login.id());
    assert_eq!(again.label(), login.label());
}

#[tokio::test]
async fn a_seal_says_which_fields_changed() {
    let up = Upstream::start().await;
    let vault = Arc::new(Vault::default());
    let (_, login) = signed_in(vault.clone());
    let first = r#"{"access_token":"a-TEST-1","refresh_token":"r-TEST-1","expires_in":1200}"#;
    let sealed = seal_answer(&up, &login, first).await;
    assert_eq!(
        sealed.fields,
        named(&[("access_token", true), ("refresh_token", false)])
    );
    assert!(
        vault.written().is_empty(),
        "an echoed, unchanged refresh token writes nothing"
    );
    let same = r#"{"access_token":"a-TEST-1","expires_in":1200}"#;
    let sealed = seal_answer(&up, &login, same).await;
    assert_eq!(sealed.fields, named(&[("access_token", false)]));
    let sealed = seal_answer(&up, &login, TOKENS).await;
    assert_eq!(
        sealed.fields,
        named(&[("access_token", true), ("refresh_token", true)])
    );
}

#[tokio::test]
async fn an_empty_string_is_never_sealed_over_a_value() {
    let up = Upstream::start().await;
    let vault = Arc::new(Vault::default());
    let (_, login) = signed_in(vault.clone());
    seal_answer(&up, &login, TOKENS).await;
    let empty = r#"{"access_token":"","refresh_token":"","expires_in":1200}"#;
    let sealed = seal_answer(&up, &login, empty).await;
    assert!(sealed.fields.is_empty());
    assert_eq!(sealed.body, json!({"expires_in": 1200}));
    assert_eq!(vault.written().len(), 1, "only the first seal is written");
    assert_eq!(
        tokens_heard(&up, &login).await,
        ("Bearer a-TEST-2".to_owned(), "r-TEST-2".to_owned())
    );
}

#[tokio::test]
async fn a_field_first_seen_at_seal_is_never_kept() {
    let up = Upstream::start().await;
    let vault = Arc::new(Vault::default());
    let (egress, login) = signed_in(vault.clone());
    let minted = r#"{"access_token":"a-TEST-1","id_token":"i-TEST","expires_in":1200}"#;
    let sealed = seal_answer(&up, &login, minted).await;
    assert_eq!(
        sealed.fields,
        named(&[("access_token", true), ("id_token", true)])
    );
    egress.flush();
    assert!(vault.written().is_empty(), "no admitted field changed");
    seal_answer(&up, &login, TOKENS).await;
    let written = vault.written();
    let [(_, _, fields)] = written.as_slice() else {
        panic!("one write, of the rotated refresh token");
    };
    assert_eq!(
        fields.keys().map(String::as_str).collect::<Vec<_>>(),
        ["client_id", "refresh_token"]
    );
    assert_eq!(fields["refresh_token"], "r-TEST-2");
}

#[tokio::test]
async fn a_readmitted_identity_keeps_its_sealed_fields() {
    let up = Upstream::start().await;
    let (egress, login) = signed_in(Arc::default());
    seal_answer(&up, &login, TOKENS).await;
    let again = egress.admit(sign_in("r-TEST-2"));
    assert_eq!(again.id(), login.id());
    assert_eq!(
        tokens_heard(&up, &again).await,
        ("Bearer a-TEST-2".to_owned(), "r-TEST-2".to_owned())
    );
}

/// The refresh tokens `vault` was handed, in order.
fn refreshes(vault: &Vault) -> Vec<String> {
    vault
        .written()
        .into_iter()
        .map(|(_, _, fields)| fields["refresh_token"].clone())
        .collect()
}

/// Refuses its first write as a locked vault would, then holds every later
/// one until `open`.
#[derive(Default)]
struct Gate {
    calls: AtomicUsize,
    open: Mutex<bool>,
    opened: std::sync::Condvar,
}

impl Keep for Gate {
    fn keep(
        &self,
        _: &str,
        _: &str,
        _: &[(String, Zeroizing<String>)],
        _: &[(String, Zeroizing<String>)],
    ) -> bool {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            return false;
        }
        let open = self.open.lock().expect("unpoisoned");
        drop(
            self.opened
                .wait_while(open, |open| !*open)
                .expect("unpoisoned"),
        );
        true
    }
}

#[tokio::test]
async fn a_clean_login_drops_without_waiting_on_another_logins_write() {
    let up = Upstream::start().await;
    let gate = Arc::new(Gate::default());
    let egress = Egress::keeping(gate.clone());
    let dirty = egress.admit(sign_in("r-TEST-1"));
    seal_answer(&up, &dirty, TOKENS).await;
    let flushing = {
        let egress = egress.clone();
        std::thread::spawn(move || egress.flush())
    };
    while gate.calls.load(Ordering::SeqCst) < 2 {
        std::thread::yield_now();
    }
    let clean = egress.admit(data_key("massive", "k-TEST"));
    let (dropped, done) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        drop(clean);
        dropped.send(()).expect("sent");
    });
    let waited = done.recv_timeout(HANG);
    *gate.open.lock().expect("unpoisoned") = true;
    gate.opened.notify_all();
    flushing.join().expect("flushed");
    assert!(
        waited.is_ok(),
        "the clean drop waited on the other login's write"
    );
}

#[tokio::test]
async fn a_dirty_login_no_record_names_is_written_once_one_does() {
    let up = Upstream::start().await;
    let vault = Arc::new(Vault {
        locked: 1,
        ..Vault::default()
    });
    let (egress, login) = signed_in(vault.clone());
    seal_answer(&up, &login, TOKENS).await;
    egress.forget("tradestation", "tradestation_live");
    egress.flush();
    assert!(vault.written().is_empty(), "no record to write it under");
    egress.admit(sign_in("r-TEST-2"));
    egress.flush();
    assert_eq!(refreshes(&vault), ["r-TEST-2"]);
}

#[tokio::test]
async fn a_superseded_identity_admits_the_login_that_rotated_it() {
    let up = Upstream::start().await;
    let (egress, login) = signed_in(Arc::default());
    seal_answer(&up, &login, TOKENS).await;
    let stale = egress.admit(sign_in("r-TEST-1"));
    assert_eq!(stale.id(), login.id());
    assert_eq!(
        egress
            .login("tradestation", "tradestation_live")
            .expect("re-pointed")
            .id(),
        login.id()
    );
    assert_eq!(
        tokens_heard(&up, &stale).await,
        ("Bearer a-TEST-2".to_owned(), "r-TEST-2".to_owned()),
        "the stale grant replaced no held field"
    );
    let mut other = sign_in("r-TEST-1");
    other.fields[0].1 = Zeroizing::new("c-TEST-OTHER".to_owned());
    assert_ne!(
        egress.admit(other).id(),
        login.id(),
        "a relink is another login"
    );
}

#[tokio::test]
async fn a_readmit_of_a_dirty_login_writes_it() {
    let up = Upstream::start().await;
    let vault = Arc::new(Vault::default());
    let (egress, login) = signed_in(vault.clone());
    egress.forget("tradestation", "tradestation_live");
    seal_answer(&up, &login, TOKENS).await;
    assert!(vault.written().is_empty(), "no record to write it under");
    egress.admit(sign_in("r-TEST-1"));
    assert_eq!(refreshes(&vault), ["r-TEST-2"], "written at the admit");
}

/// Locked for its first write; holds its second until `gate` opens, after
/// saying so on `entered`.
struct Slow {
    tries: AtomicUsize,
    entered: Mutex<std::sync::mpsc::Sender<()>>,
    gate: Mutex<std::sync::mpsc::Receiver<()>>,
    vault: Vault,
}

impl Keep for Slow {
    fn keep(
        &self,
        plugin: &str,
        record: &str,
        fields: &[(String, Zeroizing<String>)],
        was: &[(String, Zeroizing<String>)],
    ) -> bool {
        match self.tries.fetch_add(1, Ordering::SeqCst) {
            0 => return false,
            1 => {
                self.entered
                    .lock()
                    .expect("unpoisoned")
                    .send(())
                    .expect("heard");
                self.gate
                    .lock()
                    .expect("unpoisoned")
                    .recv()
                    .expect("opened");
            }
            _ => {}
        }
        self.vault.keep(plugin, record, fields, was)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn writes_of_one_login_land_in_order() {
    let up = Upstream::start().await;
    let (entered, inside) = std::sync::mpsc::channel();
    let (open, gate) = std::sync::mpsc::channel();
    let slow = Arc::new(Slow {
        tries: AtomicUsize::new(0),
        entered: Mutex::new(entered),
        gate: Mutex::new(gate),
        vault: Vault::default(),
    });
    let egress = Egress::keeping(slow.clone());
    let login = egress.admit(sign_in("r-TEST-1"));
    seal_answer(&up, &login, TOKENS).await;
    let flushing = {
        let egress = egress.clone();
        std::thread::spawn(move || egress.flush())
    };
    inside.recv().expect("the flush is inside Keep");
    let third = r#"{"access_token":"a-TEST-3","refresh_token":"r-TEST-3","expires_in":1200}"#;
    up.answer(200, third).await;
    let rb = reqwest::Client::new().post(format!("{}/oauth/token", up.http()));
    let response = login.send(rb).await.expect("sent");
    // The seal writes under the flush's turn, so it waits there: the table
    // holds its token just before it does, and only then may the flush go on.
    let sealing = tokio::spawn({
        let login = login.clone();
        async move { login.seal(response, SEALED).await.expect("sealed") }
    });
    tokio::time::timeout(HANG, async {
        while field_heard(&up, &login, "refresh_token").await != "r-TEST-3" {}
    })
    .await
    .expect("the seal reached the table");
    open.send(()).expect("the flush waits");
    sealing.await.expect("sealed");
    flushing.join().expect("flushed");
    assert_eq!(refreshes(&slow.vault), ["r-TEST-2", "r-TEST-3"]);
}

#[tokio::test]
async fn a_readmit_hands_only_what_the_grant_names_and_what_was_sealed() {
    let up = Upstream::start().await;
    let egress = Egress::new();
    let mut first = sign_in("r-TEST-1");
    first
        .fields
        .push(("client_secret", Zeroizing::new("s-TEST".to_owned())));
    let login = egress.admit(first);
    let secret = login.secret("client_secret");
    seal_answer(
        &up,
        &login,
        r#"{"access_token":"a-TEST-1","expires_in":1200}"#,
    )
    .await;
    let again = egress.admit(sign_in("r-TEST-1"));
    assert_eq!(again.id(), login.id());
    up.answer(200, "{}").await;
    let rb = reqwest::Client::new()
        .post(format!("{}/oauth/token", up.http()))
        .header("authorization", bearer(&again, "access_token"))
        .header("x-secret", secret.to_string());
    let why = refused(again.send(rb).await);
    assert!(why.contains("no value yet"), "{why}");
    assert_eq!(
        tokens_heard(&up, &again).await,
        ("Bearer a-TEST-1".to_owned(), "r-TEST-1".to_owned()),
        "the sealed, never admitted access token stays"
    );
}

/// The value `login`'s `field` is sent as.
async fn field_heard(up: &Upstream, login: &Login, field: &str) -> String {
    up.answer(200, "{}").await;
    let rb = reqwest::Client::new()
        .get(format!("{}/v3/brokerage/accounts", up.http()))
        .header("x-field", login.secret(field).to_string());
    login.send(rb).await.expect("sent");
    let sent = up.sent().await;
    let Some(Sent::Http { headers, .. }) = sent.last() else {
        panic!("a request");
    };
    headers["x-field"].clone()
}

/// A seal the locked vault refused, its record since forgotten, is written to
/// that record when the last holder drops, and the login then leaves.
#[tokio::test]
async fn an_unwritten_seal_is_kept_under_its_forgotten_record_at_the_last_drop() {
    let up = Upstream::start().await;
    let vault = Arc::new(Vault {
        locked: 1,
        ..Vault::default()
    });
    let (egress, login) = signed_in(vault.clone());
    let first = login.id().clone();
    seal_answer(&up, &login, TOKENS).await;
    egress.forget("tradestation", "tradestation_live");
    assert!(refreshes(&vault).is_empty(), "held: nothing written");
    drop(login);
    assert_eq!(refreshes(&vault), ["r-TEST-2"]);
    let again = egress.admit(sign_in("r-TEST-1"));
    assert_ne!(again.id(), &first, "the written login left the table");
}

/// An unlink, a rotation the old login seals while held, then a relink of
/// the same client under the same record: the old login's last drop hands
/// `Keep` nothing for the record the relink now names.
#[tokio::test]
async fn a_relinked_record_never_takes_the_old_logins_late_rotation() {
    let up = Upstream::start().await;
    let vault = Arc::new(Vault::default());
    let (egress, old) = signed_in(vault.clone());
    egress.forget("tradestation", "tradestation_live");
    seal_answer(&up, &old, TOKENS).await;
    let relinked = egress.admit(sign_in("r-TEST-RELINK"));
    assert_ne!(relinked.id(), old.id());
    drop(old);
    assert!(refreshes(&vault).is_empty(), "{:?}", refreshes(&vault));
}

#[tokio::test]
async fn a_replaced_value_outside_the_identity_never_overwrites_its_rotation() {
    let up = Upstream::start().await;
    let vault = Arc::new(Vault {
        locked: 1,
        ..Vault::default()
    });
    let by_client = || Grant {
        identity: &["client_id"],
        ..sign_in("r-TEST-1")
    };
    let egress = Egress::keeping(vault.clone());
    let login = egress.admit(by_client());
    seal_answer(&up, &login, TOKENS).await;
    let again = egress.admit(by_client());
    assert_eq!(again.id(), login.id());
    assert_eq!(field_heard(&up, &again, "refresh_token").await, "r-TEST-2");
    assert_eq!(refreshes(&vault), ["r-TEST-2"]);
}

#[tokio::test]
async fn a_stale_grant_still_brings_its_other_new_values() {
    let up = Upstream::start().await;
    let with_secret = |secret: &str| {
        let mut grant = sign_in("r-TEST-1");
        grant
            .fields
            .push(("client_secret", Zeroizing::new(secret.to_owned())));
        grant
    };
    let egress = Egress::new();
    let login = egress.admit(with_secret("s-TEST-1"));
    seal_answer(&up, &login, TOKENS).await;
    let again = egress.admit(with_secret("s-TEST-2"));
    assert_eq!(again.id(), login.id());
    assert_eq!(field_heard(&up, &again, "client_secret").await, "s-TEST-2");
    assert_eq!(field_heard(&up, &again, "refresh_token").await, "r-TEST-2");
}

#[tokio::test]
async fn a_stale_record_is_written_at_its_admit() {
    let up = Upstream::start().await;
    let vault = Arc::new(Vault::default());
    let (egress, login) = signed_in(vault.clone());
    egress.admit(Grant {
        record: "tradestation_sim",
        ..sign_in("r-TEST-1")
    });
    egress.forget("tradestation", "tradestation_live");
    seal_answer(&up, &login, TOKENS).await;
    egress.admit(sign_in("r-TEST-1"));
    let live: Vec<_> = (vault.written().into_iter())
        .filter(|(_, record, _)| record == "tradestation_live")
        .map(|(_, _, fields)| fields["refresh_token"].clone())
        .collect();
    assert_eq!(live, ["r-TEST-2"]);
}

#[tokio::test]
async fn a_deflate_dial_offers_the_extension_and_swaps_the_query() {
    let up = Upstream::start().await;
    up.say(vec![Message::text("hello"), Message::text("joined")])
        .await;
    let (_, login) = fixed("unusual-whales", &["key"], &[("key", "k-TEST")]);
    let url = format!("{}/socket?token={}", up.ws(), login.secret("key"));
    let mut ws = login.dial_deflate(url).await.expect("dialled");
    let hello = ws.next().await.expect("a frame").expect("readable");
    assert_eq!(hello, Message::text("hello"));
    ws.send(Message::text("join")).await.expect("sent");
    let joined = ws.next().await.expect("a frame").expect("readable");
    assert_eq!(joined, Message::text("joined"));
    let sent = up.sent().await;
    let [
        Sent::Handshake { target, headers },
        Sent::Frame { payload, .. },
    ] = sent.as_slice()
    else {
        panic!("one handshake and one frame");
    };
    assert_eq!(target, "/socket?token=k-TEST");
    assert!(
        headers["sec-websocket-extensions"].starts_with("permessage-deflate"),
        "{}",
        headers["sec-websocket-extensions"]
    );
    assert_eq!(payload, b"join");
}

/// A server that answers one upgrade agreeing to permessage-deflate, then
/// sends `text` as one compressed frame (RSV1 set) and holds the socket.
async fn deflating(text: &'static str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let at = listener.local_addr().expect("a bound address");
    tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.expect("a dial");
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            request.push(tcp.read_u8().await.expect("a request byte"));
        }
        let request = String::from_utf8(request).expect("a text request");
        let key = request
            .lines()
            .find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("sec-websocket-key")
                    .then(|| value.trim().to_owned())
            })
            .expect("a key");
        let accept = tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes());
        let answer = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Accept: {accept}\r\nSec-WebSocket-Extensions: permessage-deflate\r\n\r\n"
        );
        tcp.write_all(answer.as_bytes()).await.expect("answered");
        let mut deflate = flate2::Compress::new(flate2::Compression::default(), false);
        let mut payload = Vec::with_capacity(256);
        deflate
            .compress_vec(text.as_bytes(), &mut payload, flate2::FlushCompress::Sync)
            .expect("deflated");
        // RFC 7692 7.2.1: the sync flush's empty block is left off.
        assert!(payload.ends_with(&[0, 0, 0xff, 0xff]));
        payload.truncate(payload.len() - 4);
        let mut frame = vec![0xC1, u8::try_from(payload.len()).expect("a short frame")];
        frame.extend(payload);
        tcp.write_all(&frame).await.expect("sent");
        let mut rest = Vec::new();
        let _ = tcp.read_to_end(&mut rest).await;
    });
    format!("ws://{at}/socket")
}

#[tokio::test]
async fn a_compressed_frame_is_inflated() {
    let text = r#"["option_trades:SPY",{"price":"1.25","size":3}]"#;
    let url = deflating(text).await;
    let (_, login) = fixed("unusual-whales", &["key"], &[("key", "k-TEST")]);
    let mut ws = login.dial_deflate(url).await.expect("dialled");
    let read = tokio::time::timeout(HANG, ws.next())
        .await
        .expect("in time");
    assert_eq!(
        read.expect("a frame").expect("readable"),
        Message::text(text)
    );
}

#[tokio::test]
async fn a_refused_upgrade_states_its_status_and_no_value() {
    let up = Upstream::start().await;
    up.answer(403, "token k-TEST is not entitled").await;
    let (_, login) = fixed("unusual-whales", &["key"], &[("key", "k-TEST")]);
    let url = format!(
        "{}/socket?token={}",
        up.http().replacen("http", "ws", 1),
        login.secret("key")
    );
    let Err(e) = login.dial_deflate(url).await else {
        panic!("dialled");
    };
    assert!(matches!(e, SendError::Handshake(403)), "{e}");
    assert!(!format!("{e} {e:?}").contains("k-TEST"));
}
