use super::*;
use std::sync::{Arc, Mutex};
use taji_plugin::channel::{Markup, Reply};
use tokio::net::TcpListener;
use wiremock::matchers::{body_bytes, body_json, body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn secret() -> Secret {
    [("app_token", "xapp-1"), ("bot_token", "xoxb-1")]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

fn ok(body: Value) -> ResponseTemplate {
    let mut body = body;
    body["ok"] = true.into();
    ResponseTemplate::new(200).set_body_json(body)
}

async fn api(name: &str, answer: ResponseTemplate, server: &MockServer) {
    Mock::given(method("POST"))
        .and(path(format!("/{name}")))
        .respond_with(answer)
        .mount(server)
        .await;
}

#[tokio::test]
async fn link_proves_both_tokens_and_leaves_the_owner_to_the_code() {
    let server = MockServer::start().await;
    Mock::given(path("/auth.test"))
        .and(header("authorization", "Bearer xoxb-1"))
        .respond_with(ok(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/apps.connections.open"))
        .and(header("authorization", "Bearer xapp-1"))
        .respond_with(ok(json!({ "url": "wss://x" })))
        .expect(1)
        .mount(&server)
        .await;
    let said = Arc::new(Mutex::new(Vec::new()));
    let seen = said.clone();
    let linked = Slack::at(&server.uri())
        .link(
            secret(),
            &Report::new(move |s| seen.lock().unwrap().push(s)),
        )
        .await
        .unwrap();
    assert_eq!(
        said.lock().unwrap().first(),
        Some(&taji_plugin::report::Said::At("type".into()))
    );
    assert_eq!(linked.owner, None);
    assert_eq!(linked.secret, secret());
}

#[tokio::test]
async fn link_turns_refused_tokens_into_words_and_keeps_missing_field_and_unreached() {
    let server = MockServer::start().await;
    api(
        "auth.test",
        ResponseTemplate::new(200).set_body_json(json!({ "ok": false, "error": "invalid_auth" })),
        &server,
    )
    .await;
    let slack = Slack::at(&server.uri());
    let Err(Failed::Word(word)) = slack.link(secret(), &Report::new(|_| {})).await else {
        panic!("a refused bot token must fail with Failed::Word")
    };
    assert_eq!(word, "invalid_key");

    let server = MockServer::start().await;
    api("auth.test", ok(json!({})), &server).await;
    api(
        "apps.connections.open",
        ResponseTemplate::new(200).set_body_json(json!({ "ok": false, "error": "missing_scope" })),
        &server,
    )
    .await;
    let slack = Slack::at(&server.uri());
    let Err(Failed::Word(word)) = slack.link(secret(), &Report::new(|_| {})).await else {
        panic!("a refused app token must fail with Failed::Word")
    };
    assert_eq!(word, "invalid_app_token");

    for missing in ["bot_token", "app_token"] {
        let mut partial = secret();
        partial.remove(missing);
        assert!(
            matches!(
                slack.link(partial, &Report::new(|_| {})).await,
                Err(Failed::Refused(_))
            ),
            "missing {missing} must remain Failed::Refused"
        );
    }

    assert!(matches!(
        Slack::at("http://127.0.0.1:1")
            .link(secret(), &Report::new(|_| {}))
            .await,
        Err(Failed::Unreached(_))
    ));
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).expect("two hex digits");
            out.push(u8::from_str_radix(hex, 16).expect("valid hex byte"));
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).expect("valid utf-8")
}

#[test]
fn manifest_app_step_url_decodes_to_the_expected_json() {
    let manifest = Slack::default().manifest();
    let form = manifest
        .link
        .iter()
        .find(|f| f.form == "slack")
        .expect("slack form");
    assert!(form.pairs);
    let app = form.steps.iter().find(|s| s.id == "app").expect("app step");
    let open = app.open.as_deref().expect("app step open URL");
    let encoded = open
        .strip_prefix("https://api.slack.com/apps?new_app=1&manifest_json=")
        .expect("new_app manifest_json URL");
    let decoded = percent_decode(encoded);
    let expected = r#"{"display_information":{"name":"Taji"},"features":{"bot_user":{"display_name":"Taji"},"app_home":{"messages_tab_enabled":true,"messages_tab_read_only_enabled":false}},"oauth_config":{"scopes":{"bot":["chat:write","im:write","im:history","files:write"]}},"settings":{"event_subscriptions":{"bot_events":["message.im"]},"interactivity":{"is_enabled":true},"socket_mode_enabled":true}}"#;
    assert_eq!(decoded, expected);
    let got_json: Value = serde_json::from_str(&decoded).expect("valid json");
    let expected_json: Value = serde_json::from_str(expected).expect("valid expected json");
    assert_eq!(got_json, expected_json);
}

#[tokio::test]
async fn send_opens_the_owners_dm_and_posts_the_text() {
    let server = MockServer::start().await;
    Mock::given(path("/conversations.open"))
        .and(header("authorization", "Bearer xoxb-1"))
        .and(body_json(json!({ "users": "U1" })))
        .respond_with(ok(json!({ "channel": { "id": "D1" } })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/chat.postMessage"))
        .and(body_json(json!({ "channel": "D1", "markdown_text": "hi" })))
        .respond_with(ok(json!({ "ts": "1700000000.000100" })))
        .expect(1)
        .mount(&server)
        .await;
    let slack = Slack::at(&server.uri());
    assert_eq!(slack.caps().text_limit, 12_000);
    assert_eq!(slack.markup(), Markup::Markdown);
    let msg = Outbound {
        text: "hi".into(),
        image: None,
    };
    let sent = slack.send(&secret(), "U1", &msg).await.unwrap();
    assert_eq!(sent, "1700000000.000100");
}

#[tokio::test]
async fn an_image_send_answers_the_texts_ts_else_the_file_id() {
    let server = MockServer::start().await;
    let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
    api(
        "conversations.open",
        ok(json!({ "channel": { "id": "D1" } })),
        &server,
    )
    .await;
    Mock::given(path("/chat.postMessage"))
        .and(body_json(
            json!({ "channel": "D1", "markdown_text": "SPY" }),
        ))
        .respond_with(ok(json!({ "ts": "1700000000.000100" })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/files.getUploadURLExternal"))
        .and(body_string_contains("length=7"))
        .and(body_string_contains("filename="))
        .respond_with(ok(
            json!({ "upload_url": format!("{}/upload", server.uri()), "file_id": "F1" }),
        ))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(path("/upload"))
        .and(body_bytes(png.clone()))
        .respond_with(ResponseTemplate::new(200))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(path("/files.completeUploadExternal"))
        .and(body_json(json!({
            "files": [{ "id": "F1", "title": "taji.png" }],
            "channel_id": "D1",
        })))
        .respond_with(ok(json!({ "files": [{ "id": "F1" }] })))
        .expect(2)
        .mount(&server)
        .await;
    let msg = Outbound {
        text: "SPY".into(),
        image: Some(png.clone()),
    };
    let slack = Slack::at(&server.uri());
    let sent = slack.send(&secret(), "U1", &msg).await.unwrap();
    assert_eq!(sent, "1700000000.000100");
    let bare = Outbound {
        text: String::new(),
        image: Some(png),
    };
    assert_eq!(slack.send(&secret(), "U1", &bare).await.unwrap(), "F1");
    let reqs = server.received_requests().await.unwrap();
    let paths: Vec<_> = reqs.iter().map(|r| r.url.path()).collect();
    assert_eq!(
        paths,
        [
            "/conversations.open",
            "/chat.postMessage",
            "/files.getUploadURLExternal",
            "/upload",
            "/files.completeUploadExternal",
            "/conversations.open",
            "/files.getUploadURLExternal",
            "/upload",
            "/files.completeUploadExternal",
        ]
    );
}

/// The upload URL is signed: whoever holds it can post the file.
#[tokio::test]
async fn a_failed_upload_does_not_say_its_url() {
    let server = MockServer::start().await;
    api(
        "conversations.open",
        ok(json!({ "channel": { "id": "D1" } })),
        &server,
    )
    .await;
    let slot = json!({ "upload_url": "http://127.0.0.1:1/upload?sig=signed", "file_id": "F1" });
    api("files.getUploadURLExternal", ok(slot), &server).await;
    let msg = Outbound {
        text: String::new(),
        image: Some(b"\x89PNG".to_vec()),
    };
    let failed = Slack::at(&server.uri()).send(&secret(), "U1", &msg).await;
    let why = format!("{:?}", failed.unwrap_err());
    assert!(why.contains("Slack upload"), "{why}");
    assert!(!why.contains("signed"), "{why}");
}

#[tokio::test]
async fn send_framed_posts_markdown_and_actions_blocks_and_omits_actions_when_empty() {
    let server = MockServer::start().await;
    api(
        "conversations.open",
        ok(json!({ "channel": { "id": "D1" } })),
        &server,
    )
    .await;
    Mock::given(path("/chat.postMessage"))
        .and(body_json(json!({
            "channel": "D1",
            "text": "Allow Bash? yes abcde",
            "blocks": [
                {
                    "type": "markdown",
                    "text": "**Allow `Bash`?**\n```\nls\n```",
                },
                {
                    "type": "actions",
                    "elements": [
                        {
                            "type": "button",
                            "text": { "type": "plain_text", "text": "Yes" },
                            "action_id": "reply_0",
                            "value": "yes abcde",
                            "style": "primary",
                        },
                        {
                            "type": "button",
                            "text": { "type": "plain_text", "text": "Always" },
                            "action_id": "reply_1",
                            "value": "always abcde",
                        },
                        {
                            "type": "button",
                            "text": { "type": "plain_text", "text": "No" },
                            "action_id": "reply_2",
                            "value": "no abcde",
                            "style": "danger",
                        },
                    ],
                },
            ],
        })))
        .respond_with(ok(json!({ "ts": "1700000000.000200" })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/chat.postMessage"))
        .and(body_json(json!({
            "channel": "D1",
            "text": "Time alert: 09:35 ET",
            "blocks": [
                {
                    "type": "markdown",
                    "text": "**Morning**\nTime alert: 09:35 ET",
                },
            ],
        })))
        .respond_with(ok(json!({ "ts": "1700000000.000300" })))
        .expect(1)
        .mount(&server)
        .await;

    let slack = Slack::at(&server.uri());
    let card = Frame {
        title: "Allow `Bash`?".into(),
        body: "```\nls\n```".into(),
        replies: vec![
            Reply {
                label: "Yes".into(),
                text: "yes abcde".into(),
                tone: Tone::Yes,
            },
            Reply {
                label: "Always".into(),
                text: "always abcde".into(),
                tone: Tone::Plain,
            },
            Reply {
                label: "No".into(),
                text: "no abcde".into(),
                tone: Tone::No,
            },
        ],
    };
    let ts = slack
        .send_framed(&secret(), "U1", "Allow Bash? yes abcde", &card)
        .await
        .unwrap();
    assert_eq!(ts, "1700000000.000200");

    let alert = Frame {
        title: "Morning".into(),
        body: "Time alert: 09:35 ET".into(),
        replies: vec![],
    };
    let ts = slack
        .send_framed(&secret(), "U1", "Time alert: 09:35 ET", &alert)
        .await
        .unwrap();
    assert_eq!(ts, "1700000000.000300");
}

fn event(extra: Value) -> Value {
    let mut event = json!({
        "type": "message", "channel_type": "im", "channel": "D1",
        "user": "U1", "text": "hello", "ts": "1700000000.000100",
    });
    for (k, v) in extra.as_object().unwrap() {
        event[k] = v.clone();
    }
    event
}

fn envelope(id: &str, kind: &str, event: Value) -> Message {
    let frame = json!({ "envelope_id": id, "type": kind, "payload": { "event": event } });
    Message::text(frame.to_string())
}

async fn recv(ws: &mut tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>) -> Value {
    loop {
        let Message::Text(raw) = ws.next().await.unwrap().unwrap() else {
            continue;
        };
        return serde_json::from_str(raw.as_str()).unwrap();
    }
}

#[tokio::test]
async fn run_acknowledges_every_envelope_forwards_only_the_owners_dms_and_reconnects() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let acks = Arc::new(Mutex::new(Vec::new()));
    let fake = tokio::spawn({
        let acks = acks.clone();
        async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            ws.send(Message::text(json!({ "type": "hello" }).to_string()))
                .await
                .unwrap();
            let sent = [
                envelope("e1", "events_api", event(json!({}))),
                envelope("e2", "events_api", event(json!({ "bot_id": "B1" }))),
                envelope(
                    "e3",
                    "events_api",
                    event(json!({ "subtype": "message_changed" })),
                ),
                envelope(
                    "e4",
                    "events_api",
                    event(json!({ "channel_type": "channel" })),
                ),
                envelope("e5", "slash_commands", event(json!({}))),
            ];
            let n = sent.len();
            for frame in sent {
                ws.send(frame).await.unwrap();
            }
            for _ in 0..n {
                let ack = recv(&mut ws).await;
                acks.lock().unwrap().push(ack);
            }
            let bye = json!({ "type": "disconnect", "reason": "refresh_requested" });
            ws.send(Message::text(bye.to_string())).await.unwrap();

            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let again = event(json!({ "text": "again", "ts": "1700000001.000200" }));
            ws.send(envelope("e6", "events_api", again)).await.unwrap();
            let ack = recv(&mut ws).await;
            acks.lock().unwrap().push(ack);
            ws.close(None).await.unwrap();
        }
    });
    let server = MockServer::start().await;
    Mock::given(path("/apps.connections.open"))
        .and(header("authorization", "Bearer xapp-1"))
        .respond_with(ok(json!({ "url": format!("ws://{addr}") })))
        .expect(2)
        .mount(&server)
        .await;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let inbox = Inbox::new({
        let heard = heard.clone();
        move |i| heard.lock().unwrap().push(i)
    });
    let ended = Slack::at(&server.uri()).run(secret(), inbox).await;
    fake.await.unwrap();

    assert!(matches!(ended, Failed::Unreached(_)), "{ended:?}");
    let acked: Vec<_> = acks
        .lock()
        .unwrap()
        .iter()
        .map(|a| a["envelope_id"].clone())
        .collect();
    assert_eq!(acked, ["e1", "e2", "e3", "e4", "e5", "e6"]);
    let heard = heard.lock().unwrap();
    let got: Vec<_> = heard
        .iter()
        .map(|i| (&*i.id, &*i.sender, i.at_utc, &*i.text))
        .collect();
    assert_eq!(
        got,
        [
            ("D1:1700000000.000100", "U1", 1_700_000_000, "hello"),
            ("D1:1700000001.000200", "U1", 1_700_000_001, "again"),
        ]
    );
}

#[tokio::test]
async fn a_button_press_is_heard_as_its_value_and_the_buttons_go() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = MockServer::start().await;
    Mock::given(path("/apps.connections.open"))
        .and(header("authorization", "Bearer xapp-1"))
        .respond_with(ok(json!({ "url": format!("ws://{addr}") })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/response"))
        .and(body_json(json!({
            "replace_original": true,
            "text": "Allow Bash? yes abcde",
            "blocks": [
                {
                    "type": "markdown",
                    "text": "**Allow `Bash`?**\n```\nls\n```",
                },
            ],
        })))
        .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
        .expect(1)
        .mount(&server)
        .await;

    let response_url = format!("{}/response", server.uri());
    let acks = Arc::new(Mutex::new(Vec::new()));
    let fake = tokio::spawn({
        let acks = acks.clone();
        async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let press = json!({
                "envelope_id": "e1",
                "type": "interactive",
                "payload": {
                    "type": "block_actions",
                    "user": { "id": "U9" },
                    "container": { "type": "message", "channel_id": "D1" },
                    "message": {
                        "text": "Allow Bash? yes abcde",
                        "blocks": [
                            {
                                "type": "markdown",
                                "text": "**Allow `Bash`?**\n```\nls\n```",
                            },
                            {
                                "type": "actions",
                                "elements": [
                                    {
                                        "type": "button",
                                        "text": { "type": "plain_text", "text": "Yes" },
                                        "action_id": "reply_0",
                                        "value": "yes abcde",
                                        "style": "primary",
                                    },
                                ],
                            },
                        ],
                    },
                    "actions": [
                        {
                            "type": "button",
                            "action_id": "reply_0",
                            "value": "yes abcde",
                            "action_ts": "1700000010.000400",
                        },
                    ],
                    "response_url": response_url,
                },
            });
            let other = json!({
                "envelope_id": "e2",
                "type": "interactive",
                "payload": { "type": "view_submission" },
            });
            ws.send(Message::text(press.to_string())).await.unwrap();
            ws.send(Message::text(other.to_string())).await.unwrap();
            for _ in 0..2 {
                let ack = recv(&mut ws).await;
                acks.lock().unwrap().push(ack["envelope_id"].clone());
            }
            ws.close(None).await.unwrap();
        }
    });

    let heard = Arc::new(Mutex::new(Vec::new()));
    let inbox = Inbox::new({
        let heard = heard.clone();
        move |i| heard.lock().unwrap().push(i)
    });
    let ended = Slack::at(&server.uri()).run(secret(), inbox).await;
    fake.await.unwrap();

    assert!(matches!(ended, Failed::Unreached(_)), "{ended:?}");
    assert_eq!(*acks.lock().unwrap(), ["e1", "e2"]);
    let heard = heard.lock().unwrap();
    let got: Vec<_> = heard
        .iter()
        .map(|i| (&*i.id, &*i.sender, i.at_utc, &*i.text))
        .collect();
    assert_eq!(
        got,
        [("D1:1700000010.000400", "U9", 1_700_000_010, "yes abcde")]
    );
}

#[tokio::test]
async fn failed_response_url_is_not_retried_and_keeps_the_session_alive() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = MockServer::start().await;
    Mock::given(path("/apps.connections.open"))
        .and(header("authorization", "Bearer xapp-1"))
        .respond_with(ok(json!({ "url": format!("ws://{addr}") })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/response-fail"))
        .respond_with(ResponseTemplate::new(500))
        .expect(1)
        .mount(&server)
        .await;

    let response_url = format!("{}/response-fail", server.uri());
    let fake = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let press = json!({
            "envelope_id": "e1",
            "type": "interactive",
            "payload": {
                "type": "block_actions",
                "user": { "id": "U9" },
                "container": { "channel_id": "D1" },
                "message": { "text": "t", "blocks": [] },
                "actions": [{ "value": "no abcde", "action_ts": "1700000020.000100" }],
                "response_url": response_url,
            },
        });
        ws.send(Message::text(press.to_string())).await.unwrap();
        assert_eq!(recv(&mut ws).await["envelope_id"], "e1");
        ws.send(envelope(
            "e2",
            "events_api",
            event(json!({ "text": "after", "ts": "1700000021.000100" })),
        ))
        .await
        .unwrap();
        assert_eq!(recv(&mut ws).await["envelope_id"], "e2");
        ws.close(None).await.unwrap();
    });

    let heard = Arc::new(Mutex::new(Vec::new()));
    let inbox = Inbox::new({
        let heard = heard.clone();
        move |i| heard.lock().unwrap().push(i)
    });
    let ended = Slack::at(&server.uri()).run(secret(), inbox).await;
    fake.await.unwrap();

    assert!(matches!(ended, Failed::Unreached(_)), "{ended:?}");
    let heard = heard.lock().unwrap();
    let texts: Vec<_> = heard.iter().map(|i| i.text.as_str()).collect();
    assert_eq!(texts, ["no abcde", "after"]);
}

#[tokio::test]
async fn run_ends_refused_when_slack_refuses_the_app_token() {
    let server = MockServer::start().await;
    api(
        "apps.connections.open",
        ResponseTemplate::new(200).set_body_json(json!({ "ok": false, "error": "invalid_auth" })),
        &server,
    )
    .await;
    let ended = Slack::at(&server.uri())
        .run(secret(), Inbox::new(|_| {}))
        .await;
    assert!(matches!(ended, Failed::Refused(_)), "{ended:?}");
}

#[tokio::test(start_paused = true)]
async fn a_slow_api_call_times_out() {
    let server = MockServer::start().await;
    api(
        "conversations.open",
        ok(json!({ "channel": { "id": "D1" } })).set_delay(std::time::Duration::from_secs(2)),
        &server,
    )
    .await;
    api(
        "chat.postMessage",
        ok(json!({ "ts": "1700000000.000100" })),
        &server,
    )
    .await;
    let msg = Outbound {
        text: "hi".into(),
        image: None,
    };
    let res = Slack::at(&server.uri()).send(&secret(), "U1", &msg).await;
    assert!(
        matches!(res, Err(Failed::Unreached(_))),
        "expected timeout Unreached, got: {res:?}"
    );
}

/// An hour's wait holds every call; one of 0 s has passed.
#[tokio::test]
async fn a_429_refuses_every_call_unsent_until_its_retry_after() {
    let server = MockServer::start().await;
    api(
        "conversations.open",
        ok(json!({ "channel": { "id": "D1" } })),
        &server,
    )
    .await;
    for wait in ["3600", "0"] {
        Mock::given(path("/chat.postMessage"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("retry-after", wait)
                    .set_body_json(json!({ "ok": false, "error": "ratelimited" })),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
    }
    Mock::given(path("/chat.postMessage"))
        .respond_with(ok(json!({ "ts": "1700000000.000100" })))
        .mount(&server)
        .await;
    let slack = Slack::at(&server.uri());
    let text = |t: &str| Outbound {
        text: t.into(),
        image: None,
    };
    match slack.send(&secret(), "U1", &text("a")).await {
        Err(Failed::Unreached(why)) => assert!(why.contains("waits 3600 s"), "{why}"),
        other => panic!("{other:?}"),
    }
    let sent = server.received_requests().await.unwrap().len();
    match slack.send(&secret(), "U1", &text("b")).await {
        Err(Failed::Unreached(why)) => assert!(why.contains("it sends again in"), "{why}"),
        other => panic!("{other:?}"),
    }
    let ended = slack.run(secret(), Inbox::new(|_| {})).await;
    assert!(matches!(ended, Failed::Unreached(_)), "{ended:?}");
    assert_eq!(server.received_requests().await.unwrap().len(), sent);

    let slack = Slack::at(&server.uri());
    match slack.send(&secret(), "U1", &text("a")).await {
        Err(Failed::Unreached(why)) => assert!(why.contains("waits 0 s"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        slack.send(&secret(), "U1", &text("c")).await.unwrap(),
        "1700000000.000100"
    );
}

#[tokio::test]
async fn failed_response_url_error_omits_the_url() {
    let msg = Slack::default()
        .clear_buttons("http://127.0.0.1:1/secret-response-token", json!({}))
        .await
        .expect("error message");
    assert!(!msg.contains("secret-response-token"), "leaked URL: {msg}");
    assert!(!msg.contains("127.0.0.1"), "leaked host: {msg}");
}

#[tokio::test]
async fn link_disabled_ends_run_refused_without_reconnecting() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let fake = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
        let bye = json!({ "type": "disconnect", "reason": "link_disabled" });
        ws.send(Message::text(bye.to_string())).await.unwrap();
    });
    let server = MockServer::start().await;
    Mock::given(path("/apps.connections.open"))
        .respond_with(ok(json!({ "url": format!("ws://{addr}") })))
        .expect(1)
        .mount(&server)
        .await;
    let ended = Slack::at(&server.uri())
        .run(secret(), Inbox::new(|_| {}))
        .await;
    fake.await.unwrap();
    assert!(matches!(ended, Failed::Refused(_)), "{ended:?}");
}
