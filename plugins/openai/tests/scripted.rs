//! Scripted tests for `taji-openai` against a local `tokio-tungstenite` server
//! replaying OpenAI Realtime GA event sequences.

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::{FutureExt, SinkExt, StreamExt};
use serde_json::{Value, json};
use taji_openai::{MODEL, OpenAi};
use taji_plugin::voice::{
    Failed, Format, Input, Output, RECONNECT_WAITS, Secret, Setup, Tool, Voice,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    ErrorResponse, Request as WsRequest, Response as WsResponse,
};
use tokio_tungstenite::tungstenite::http::StatusCode;
use tokio_tungstenite::{WebSocketStream, accept_hdr_async};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

type ServerWs = WebSocketStream<TcpStream>;

/// A wait ends on an event; this only ends a hang.
const HANG: Duration = Duration::from_secs(60);

const TEST_KEY: &str = "sk-test-secret-key";
/// 40 ms of 24 kHz PCM16 mono, the page's chunk.
const CHUNK_LEN: usize = 1_920;

fn secret() -> Secret {
    Secret::from([("key".to_string(), TEST_KEY.to_string())])
}

fn spoken_pcm() -> Vec<u8> {
    vec![0x11u8; CHUNK_LEN]
}

fn setup() -> Setup {
    Setup {
        voice: "marin".into(),
        vocabulary: Vec::new(),
        instructions: "Speak briefly and call dispatch tools.".into(),
    }
}

async fn say(ws: &mut ServerWs, frame: Value) {
    ws.send(Message::text(frame.to_string())).await.unwrap();
}

async fn hear(ws: &mut ServerWs) -> Value {
    loop {
        match ws.next().await.expect("socket open").expect("ws frame") {
            Message::Text(text) => return serde_json::from_str(text.as_str()).unwrap(),
            Message::Ping(p) => ws.send(Message::Pong(p)).await.unwrap(),
            Message::Close(_) => panic!("client closed unexpectedly"),
            _ => {}
        }
    }
}

// `tokio-tungstenite`'s `Callback` trait fixes the error type to `ErrorResponse`.
#[allow(clippy::result_large_err)]
async fn accept_with_auth(listener: &TcpListener) -> ServerWs {
    let (tcp, _) = listener.accept().await.unwrap();
    let expected = format!("Bearer {TEST_KEY}");
    accept_hdr_async(
        tcp,
        move |req: &WsRequest, resp: WsResponse| -> Result<WsResponse, ErrorResponse> {
            let auth = req
                .headers()
                .get("authorization")
                .and_then(|v| v.to_str().ok());
            assert_eq!(auth, Some(expected.as_str()));
            Ok(resp)
        },
    )
    .await
    .unwrap()
}

#[allow(clippy::result_large_err)]
fn refuse_the_key(_: &WsRequest, _: WsResponse) -> Result<WsResponse, ErrorResponse> {
    let mut resp = ErrorResponse::new(None);
    *resp.status_mut() = StatusCode::UNAUTHORIZED;
    Err(resp)
}

async fn handshake(ws: &mut ServerWs) -> Value {
    say(
        ws,
        json!({
            "type": "session.created",
            "event_id": "evt_0",
            "session": { "id": "sess_1", "type": "realtime", "model": MODEL }
        }),
    )
    .await;
    let update = hear(ws).await;
    assert_eq!(update["type"], "session.update");
    say(
        ws,
        json!({
            "type": "session.updated",
            "event_id": "evt_1",
            "session": update["session"]
        }),
    )
    .await;
    update
}

async fn recv_output(rx: &mut mpsc::Receiver<Output>) -> Output {
    tokio::time::timeout(HANG, rx.recv())
        .await
        .expect("timed out waiting for Output")
        .expect("says channel closed")
}

#[test]
fn metadata_and_default_url() {
    let arm = OpenAi::default();
    assert_eq!(arm.id(), "openai");
    assert_eq!(arm.name(), "OpenAI");
    assert_eq!(arm.fields(), ["key"]);
    assert_eq!(
        arm.format(),
        Format {
            input_hz: 24_000,
            output_hz: 24_000
        }
    );
    assert_eq!(
        arm.url,
        format!("wss://api.openai.com/v1/realtime?model={MODEL}")
    );
}

async fn listen() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/v1/realtime?model={MODEL}",
        listener.local_addr().unwrap()
    );
    (listener, url)
}

type Run = tokio::task::JoinHandle<Result<(), Failed>>;

fn arm(url: String) -> OpenAi {
    OpenAi {
        url,
        ..OpenAi::default()
    }
}

fn start(url: String) -> (mpsc::Sender<Input>, mpsc::Receiver<Output>, Run) {
    start_with(arm(url), setup())
}

fn start_as(url: String, setup: Setup) -> (mpsc::Sender<Input>, mpsc::Receiver<Output>, Run) {
    start_with(arm(url), setup)
}

fn start_with(arm: OpenAi, setup: Setup) -> (mpsc::Sender<Input>, mpsc::Receiver<Output>, Run) {
    let (hears_tx, hears_rx) = mpsc::channel(16);
    let (says_tx, says_rx) = mpsc::channel(16);
    let handle = tokio::spawn(async move { arm.run(secret(), setup, hears_rx, says_tx).await });
    (hears_tx, says_rx, handle)
}

/// Ends the session and proves nothing followed what the test read.
async fn finish(hears: mpsc::Sender<Input>, mut says: mpsc::Receiver<Output>, handle: Run) {
    drop(hears);
    handle.await.unwrap().expect("run returns Ok(())");
    assert_eq!(says.recv().await, None);
}

async fn speech_started(ws: &mut ServerWs) {
    say(
        ws,
        json!({ "type": "input_audio_buffer.speech_started", "item_id": "item_u", "audio_start_ms": 0 }),
    )
    .await;
}

async fn committed(ws: &mut ServerWs) {
    say(
        ws,
        json!({ "type": "input_audio_buffer.committed", "item_id": "item_u", "previous_item_id": null }),
    )
    .await;
}

async fn created(ws: &mut ServerWs, id: &str) {
    say(
        ws,
        json!({ "type": "response.created", "response": { "id": id, "status": "in_progress" } }),
    )
    .await;
}

async fn audio_delta(ws: &mut ServerWs, id: &str, pcm: &[u8]) {
    say(
        ws,
        json!({
            "type": "response.output_audio.delta",
            "response_id": id,
            "item_id": format!("item_{id}"),
            "delta": STANDARD.encode(pcm),
        }),
    )
    .await;
}

async fn spoke_delta(ws: &mut ServerWs, id: &str, text: &str) {
    say(
        ws,
        json!({ "type": "response.output_audio_transcript.delta", "response_id": id, "delta": text }),
    )
    .await;
}

async fn done(ws: &mut ServerWs, id: &str, status: &str, output: Value) {
    say(
        ws,
        json!({ "type": "response.done", "response": { "id": id, "status": status, "output": output } }),
    )
    .await;
}

/// A whole spoken answer: created, one audio and one transcript delta, completed.
async fn answer(ws: &mut ServerWs, id: &str, pcm: &[u8], text: &str) {
    created(ws, id).await;
    audio_delta(ws, id, pcm).await;
    spoke_delta(ws, id, text).await;
    done(ws, id, "completed", json!([])).await;
}

async fn closed(ws: &mut ServerWs) {
    match ws.next().await {
        Some(Ok(Message::Close(_))) | None => {}
        other => panic!("expected the session to close with nothing more sent, got {other:?}"),
    }
}

#[tokio::test]
async fn the_open_frame_turns_on_semantic_vad_and_audio_is_always_appended() {
    let (listener, url) = listen().await;
    let pcm = spoken_pcm();
    let pcm_b64 = STANDARD.encode(&pcm);
    let (heard_tx, heard_rx) = tokio::sync::oneshot::channel();

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        let update = handshake(&mut ws).await;
        let sess = &update["session"];
        assert_eq!(sess["type"], "realtime");
        assert_eq!(
            sess["instructions"],
            "Speak briefly and call dispatch tools."
        );
        assert_eq!(
            sess["audio"]["input"]["turn_detection"],
            json!({ "type": "semantic_vad", "create_response": false, "interrupt_response": false })
        );
        assert_eq!(
            sess["audio"]["input"]["format"],
            json!({ "type": "audio/pcm", "rate": 24000 })
        );
        assert_eq!(
            sess["audio"]["output"]["format"],
            json!({ "type": "audio/pcm", "rate": 24000 })
        );
        assert!(sess["audio"]["input"]["transcription"]["model"].is_string());
        assert_eq!(
            sess["audio"]["input"]["noise_reduction"],
            json!({ "type": "far_field" })
        );
        let tool_names: Vec<&str> = sess["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(tool_names, Tool::ALL.map(Tool::name));

        for _ in 0..3 {
            let append = hear(&mut ws).await;
            assert_eq!(append["type"], "input_audio_buffer.append");
            assert_eq!(append["audio"], pcm_b64);
        }
        heard_tx.send(()).unwrap();
        closed(&mut ws).await;
    });

    let (hears, says, handle) = start(url);
    for _ in 0..3 {
        hears.send(Input::Audio(pcm.clone())).await.unwrap();
    }
    // Input still buffered when the session ends during the handshake is dropped.
    heard_rx.await.unwrap();
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[test]
fn the_voices_list_marin_first_with_no_duplicate() {
    let voices = OpenAi::default().voices();
    let ids: Vec<&str> = voices.iter().map(|v| v.id).collect();
    assert_eq!(
        ids,
        [
            "marin", "cedar", "alloy", "ash", "ballad", "coral", "echo", "sage", "shimmer", "verse"
        ]
    );
    assert_eq!(voices[0].tone, Some("Recommended by OpenAI"));
    assert_eq!(voices[1].tone, Some("Recommended by OpenAI"));
    assert!(voices[2..].iter().all(|v| v.tone.is_none()));
}

/// A hang-up lets the connection go only once the server's Close answers its own: dropped with the server's frames
/// unread, Windows resets the connection, and the server may never read the Close.
#[tokio::test]
async fn a_hang_up_waits_for_the_servers_close() {
    let (listener, url) = listen().await;
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
    let (reply_tx, reply_rx) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        seen_tx.send(()).unwrap();
        match ws.next().await {
            Some(Ok(Message::Close(_))) => {}
            other => panic!("expected the session's Close, got {other:?}"),
        }
        reply_rx.await.unwrap();
        let _ = ws.close(None).await;
    });

    let (hears, _says, handle) = start_with(
        OpenAi {
            close_wait: HANG,
            ..arm(url)
        },
        setup(),
    );
    seen_rx.await.unwrap();
    // Virtual time from here: the clock moves only once both ends idle, so a
    // session that let go would have finished by the sleep's end.
    tokio::time::pause();
    drop(hears);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        !handle.is_finished(),
        "the session let go before the server's Close"
    );
    reply_tx.send(()).unwrap();
    handle.await.unwrap().expect("run returns Ok(())");
    server.await.unwrap();
}

#[tokio::test]
async fn the_session_speaks_in_the_chosen_voice() {
    let (listener, url) = listen().await;
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        let update = handshake(&mut ws).await;
        assert_eq!(update["session"]["audio"]["output"]["voice"], "cedar");
        seen_tx.send(()).unwrap();
        closed(&mut ws).await;
    });

    let (hears, says, handle) = start_as(
        url,
        Setup {
            voice: "cedar".into(),
            ..setup()
        },
    );
    seen_rx.await.unwrap();
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_spoken_turn_begins_at_the_commit_and_ends_with_one_done() {
    let (listener, url) = listen().await;
    let pcm_out = vec![50u8, 60, 70, 80];
    let pcm_out_server = pcm_out.clone();

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "input_audio_buffer.append");

        speech_started(&mut ws).await;
        committed(&mut ws).await;
        // The arm commits nothing itself: the next frame is its response.create.
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        say(
            &mut ws,
            json!({
                "type": "conversation.item.input_audio_transcription.delta",
                "item_id": "item_u",
                "content_index": 0,
                "delta": "What is AAPL?"
            }),
        )
        .await;
        // Completed repeats the full transcript; the arm emits no duplicate Heard.
        say(
            &mut ws,
            json!({
                "type": "conversation.item.input_audio_transcription.completed",
                "item_id": "item_u",
                "content_index": 0,
                "transcript": "What is AAPL?"
            }),
        )
        .await;
        answer(&mut ws, "resp_1", &pcm_out_server, "Checking now.").await;
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    hears.send(Input::Audio(spoken_pcm())).await.unwrap();

    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    assert_eq!(recv_output(&mut says).await, Output::Began { spoken: true });
    assert_eq!(
        recv_output(&mut says).await,
        Output::Heard("What is AAPL?".into())
    );
    assert_eq!(recv_output(&mut says).await, Output::Audio(pcm_out));
    assert_eq!(
        recv_output(&mut says).await,
        Output::Spoke("Checking now.".into())
    );
    assert_eq!(recv_output(&mut says).await, Output::Done);
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn function_call_turn_sends_one_response_create_after_last_result() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        speech_started(&mut ws).await;
        committed(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "response.create");

        created(&mut ws, "resp_fc").await;
        done(
            &mut ws,
            "resp_fc",
            "completed",
            json!([
                {
                    "type": "function_call",
                    "call_id": "call_1",
                    "name": "open_desk",
                    "arguments": "{\"name\":\"Main\"}"
                },
                {
                    "type": "function_call",
                    "call_id": "call_2",
                    "name": "send",
                    "arguments": "{\"text\":\"check AAPL\"}"
                }
            ]),
        )
        .await;

        // First result: followed by the second result, NOT response.create.
        let r1 = hear(&mut ws).await;
        assert_eq!(r1["type"], "conversation.item.create");
        assert_eq!(r1["item"]["type"], "function_call_output");
        assert_eq!(r1["item"]["call_id"], "call_1");
        assert_eq!(r1["item"]["output"], "Opened Main.");

        let r2 = hear(&mut ws).await;
        assert_eq!(r2["type"], "conversation.item.create");
        assert_eq!(r2["item"]["call_id"], "call_2");
        assert_eq!(r2["item"]["output"], "Sent to agent.");

        // Exactly one response.create after the last result.
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        created(&mut ws, "resp_after").await;
        spoke_delta(&mut ws, "resp_after", "Opened Main and asked your agent.").await;
        done(&mut ws, "resp_after", "completed", json!([])).await;
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);

    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    assert_eq!(recv_output(&mut says).await, Output::Began { spoken: true });
    assert_eq!(
        recv_output(&mut says).await,
        Output::Call {
            id: "call_1".into(),
            tool: Tool::OpenDesk,
            arguments: json!({ "name": "Main" }),
        }
    );
    assert_eq!(
        recv_output(&mut says).await,
        Output::Call {
            id: "call_2".into(),
            tool: Tool::Send,
            arguments: json!({ "text": "check AAPL" }),
        }
    );
    // Done must not arrive between Call and Result.
    assert!(says.try_recv().is_err());

    hears
        .send(Input::Result {
            call: "call_1".into(),
            output: "Opened Main.".into(),
        })
        .await
        .unwrap();
    hears
        .send(Input::Result {
            call: "call_2".into(),
            output: "Sent to agent.".into(),
        })
        .await
        .unwrap();

    assert_eq!(
        recv_output(&mut says).await,
        Output::Spoke("Opened Main and asked your agent.".into())
    );
    assert_eq!(recv_output(&mut says).await, Output::Done);
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn speech_over_an_answer_interrupts_it_and_nothing_of_the_cut_turn_follows() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        speech_started(&mut ws).await;
        committed(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        created(&mut ws, "resp_1").await;
        audio_delta(&mut ws, "resp_1", &[1, 2]).await;

        speech_started(&mut ws).await;
        let cancel = hear(&mut ws).await;
        assert_eq!(cancel["type"], "response.cancel");
        assert_eq!(cancel["response_id"], "resp_1");
        // Late deltas and a call of the cut response are dropped; its done ends it.
        audio_delta(&mut ws, "resp_1", &[9, 9]).await;
        spoke_delta(&mut ws, "resp_1", "should be dropped").await;
        done(
            &mut ws,
            "resp_1",
            "cancelled",
            json!([{
                "type": "function_call",
                "call_id": "call_cut",
                "name": "send",
                "arguments": "{\"text\":\"buy\"}"
            }]),
        )
        .await;

        committed(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        answer(&mut ws, "resp_2", &[42, 43], "Ready.").await;
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    assert_eq!(recv_output(&mut says).await, Output::Began { spoken: true });
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![1, 2]));
    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    assert_eq!(recv_output(&mut says).await, Output::Done);
    assert_eq!(recv_output(&mut says).await, Output::Began { spoken: true });
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![42, 43]));
    assert_eq!(recv_output(&mut says).await, Output::Spoke("Ready.".into()));
    assert_eq!(recv_output(&mut says).await, Output::Done);
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn speech_while_a_call_waits_ends_its_turn_and_the_late_result_resumes_nothing() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        speech_started(&mut ws).await;
        committed(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        created(&mut ws, "resp_wait").await;
        done(
            &mut ws,
            "resp_wait",
            "completed",
            json!([{
                "type": "function_call",
                "call_id": "call_late",
                "name": "send",
                "arguments": "{\"text\":\"price\"}"
            }]),
        )
        .await;

        // No response is active, so nothing is cancelled: the next frame is the late result.
        speech_started(&mut ws).await;
        let item = hear(&mut ws).await;
        assert_eq!(item["type"], "conversation.item.create");
        assert_eq!(item["item"]["type"], "function_call_output");
        assert_eq!(item["item"]["call_id"], "call_late");
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    assert_eq!(recv_output(&mut says).await, Output::Began { spoken: true });
    assert_eq!(
        recv_output(&mut says).await,
        Output::Call {
            id: "call_late".into(),
            tool: Tool::Send,
            arguments: json!({ "text": "price" }),
        }
    );
    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    assert_eq!(recv_output(&mut says).await, Output::Done);

    hears
        .send(Input::Result {
            call: "call_late".into(),
            output: "Sent.".into(),
        })
        .await
        .unwrap();
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_tell_begins_a_told_turn_with_its_text_and_one_response() {
    let (listener, url) = listen().await;
    let text = "[answer to \"q\"] AAPL is 200.";
    let expected_text = text.to_string();

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;

        let item = hear(&mut ws).await;
        assert_eq!(item["type"], "conversation.item.create");
        assert_eq!(item["item"]["type"], "message");
        assert_eq!(item["item"]["role"], "user");
        assert_eq!(item["item"]["content"][0]["type"], "input_text");
        assert_eq!(item["item"]["content"][0]["text"], expected_text);
        assert_eq!(hear(&mut ws).await["type"], "response.create");

        answer(&mut ws, "resp_tell", &[7, 8], "Apple is 200.").await;
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    hears.send(Input::Tell(text.into())).await.unwrap();

    assert_eq!(
        recv_output(&mut says).await,
        Output::Began { spoken: false }
    );
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![7, 8]));
    assert_eq!(
        recv_output(&mut says).await,
        Output::Spoke("Apple is 200.".into())
    );
    assert_eq!(recv_output(&mut says).await, Output::Done);
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_tell_during_speech_waits_for_the_spoken_turns_done() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        speech_started(&mut ws).await;
        // The Tell arrives now; the commit's response.create is still the next frame.
        let after_tell = hear(&mut ws).await;
        assert_eq!(after_tell["type"], "input_audio_buffer.append");
        committed(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        answer(&mut ws, "resp_spoken", &[1], "Yes.").await;

        let item = hear(&mut ws).await;
        assert_eq!(item["type"], "conversation.item.create");
        assert_eq!(item["item"]["content"][0]["text"], "[answer to \"q\"] done");
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        answer(&mut ws, "resp_told", &[2], "It is done.").await;
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    hears
        .send(Input::Tell("[answer to \"q\"] done".into()))
        .await
        .unwrap();
    // A frame after the Tell, so the server knows the arm has taken it.
    hears.send(Input::Audio(spoken_pcm())).await.unwrap();

    assert_eq!(recv_output(&mut says).await, Output::Began { spoken: true });
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![1]));
    assert_eq!(recv_output(&mut says).await, Output::Spoke("Yes.".into()));
    assert_eq!(recv_output(&mut says).await, Output::Done);
    assert_eq!(
        recv_output(&mut says).await,
        Output::Began { spoken: false }
    );
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![2]));
    assert_eq!(
        recv_output(&mut says).await,
        Output::Spoke("It is done.".into())
    );
    assert_eq!(recv_output(&mut says).await, Output::Done);
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_tell_waiting_through_a_drop_begins_on_the_fresh_session() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        speech_started(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "input_audio_buffer.append");
        drop(ws);

        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        // The speech so far is replayed first.
        let mut item = hear(&mut ws).await;
        while item["type"] == "input_audio_buffer.append" {
            item = hear(&mut ws).await;
        }
        assert_eq!(item["type"], "conversation.item.create");
        assert_eq!(item["item"]["content"][0]["text"], "[answer to \"q\"] done");
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    hears
        .send(Input::Tell("[answer to \"q\"] done".into()))
        .await
        .unwrap();
    // A frame after the Tell, so the server knows the arm has taken it before it drops.
    hears.send(Input::Audio(spoken_pcm())).await.unwrap();

    assert_eq!(recv_output(&mut says).await, Output::Reconnecting);
    assert_eq!(recv_output(&mut says).await, Output::Reconnected);
    assert_eq!(
        recv_output(&mut says).await,
        Output::Began { spoken: false }
    );
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_tell_during_a_running_turn_waits_for_its_done() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        let first = hear(&mut ws).await;
        assert_eq!(first["item"]["content"][0]["text"], "[answer to \"q\"] one");
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        // The second Tell, taken with the first, is not sent while the first runs.
        assert_eq!(hear(&mut ws).await["type"], "input_audio_buffer.append");
        answer(&mut ws, "resp_one", &[1], "One.").await;

        let second = hear(&mut ws).await;
        assert_eq!(
            second["item"]["content"][0]["text"],
            "[answer to \"q\"] two"
        );
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        answer(&mut ws, "resp_two", &[2], "Two.").await;
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    hears
        .send(Input::Tell("[answer to \"q\"] one".into()))
        .await
        .unwrap();
    hears
        .send(Input::Tell("[answer to \"q\"] two".into()))
        .await
        .unwrap();
    hears.send(Input::Audio(spoken_pcm())).await.unwrap();

    for (pcm, text) in [(vec![1u8], "One."), (vec![2u8], "Two.")] {
        assert_eq!(
            recv_output(&mut says).await,
            Output::Began { spoken: false }
        );
        assert_eq!(recv_output(&mut says).await, Output::Audio(pcm));
        assert_eq!(recv_output(&mut says).await, Output::Spoke(text.into()));
        assert_eq!(recv_output(&mut says).await, Output::Done);
    }
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn the_kernels_cut_cancels_the_running_turn_with_no_interrupted() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "conversation.item.create");
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        created(&mut ws, "resp_cut").await;
        audio_delta(&mut ws, "resp_cut", &[1, 2]).await;

        let cancel = hear(&mut ws).await;
        assert_eq!(cancel["type"], "response.cancel");
        assert_eq!(cancel["response_id"], "resp_cut");
        audio_delta(&mut ws, "resp_cut", &[9, 9]).await;
        spoke_delta(&mut ws, "resp_cut", "should be dropped").await;
        done(&mut ws, "resp_cut", "cancelled", json!([])).await;
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    hears
        .send(Input::Tell("[answer to \"q\"] long".into()))
        .await
        .unwrap();
    assert_eq!(
        recv_output(&mut says).await,
        Output::Began { spoken: false }
    );
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![1, 2]));
    hears.send(Input::Cut).await.unwrap();
    assert_eq!(recv_output(&mut says).await, Output::Done);
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn link_maps_401_to_invalid_key_and_quota_to_no_credit() {
    let ok_server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .and(header("Authorization", format!("Bearer {TEST_KEY}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [] })))
        .expect(1)
        .mount(&ok_server)
        .await;
    arm(ok_server.uri())
        .link(&secret())
        .await
        .expect("200 links");

    let unauth = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "error": {
                "message": format!("Incorrect API key provided: {TEST_KEY}"),
                "type": "invalid_request_error",
                "code": "invalid_api_key"
            }
        })))
        .mount(&unauth)
        .await;
    match arm(unauth.uri()).link(&secret()).await {
        Err(Failed::Word(word)) => assert_eq!(word, "invalid_key"),
        other => panic!("expected invalid_key, got {other:?}"),
    }

    let quota = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1/models"))
        .respond_with(ResponseTemplate::new(429).set_body_json(json!({
            "error": {
                "message": "You exceeded your current quota.",
                "type": "insufficient_quota",
                "code": "insufficient_quota"
            }
        })))
        .mount(&quota)
        .await;
    match arm(quota.uri()).link(&secret()).await {
        Err(Failed::Word(word)) => assert_eq!(word, "no_credit"),
        other => panic!("expected no_credit, got {other:?}"),
    }

    assert!(matches!(
        arm(quota.uri()).link(&Secret::new()).await,
        Err(Failed::Refused(_))
    ));
    assert!(matches!(
        arm("http://127.0.0.1:1".into()).link(&secret()).await,
        Err(Failed::Unreached(_))
    ));
}

#[tokio::test]
async fn link_maps_each_billing_code_to_no_credit_whatever_its_type() {
    for code in [
        "credit_balance_exhausted",
        "organization_spend_limit_exceeded",
        "project_spend_limit_exceeded",
        "api_key_spend_limit_exceeded",
        "organization_usage_limit_exceeded",
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/models"))
            .respond_with(ResponseTemplate::new(429).set_body_json(json!({
                "error": { "message": "Billing stop.", "type": "invalid_request_error", "code": code }
            })))
            .mount(&server)
            .await;
        match arm(server.uri()).link(&secret()).await {
            Err(Failed::Word(word)) => assert_eq!(word, "no_credit", "{code}"),
            other => panic!("expected no_credit for {code}, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_response_calling_only_an_unknown_tool_answers_it_and_ends_the_turn() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "ws://{}/v1/realtime?model={MODEL}",
        listener.local_addr().unwrap()
    );

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;

        assert_eq!(hear(&mut ws).await["type"], "conversation.item.create");
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        say(
            &mut ws,
            json!({
                "type": "response.created",
                "response": { "id": "resp_bogus", "status": "in_progress" }
            }),
        )
        .await;
        say(
            &mut ws,
            json!({
                "type": "response.done",
                "response": {
                    "id": "resp_bogus",
                    "status": "completed",
                    "output": [{
                        "type": "function_call",
                        "call_id": "call_bogus",
                        "name": "trade_now",
                        "arguments": "{}"
                    }]
                }
            }),
        )
        .await;

        let output = hear(&mut ws).await;
        assert_eq!(output["type"], "conversation.item.create");
        assert_eq!(output["item"]["type"], "function_call_output");
        assert_eq!(output["item"]["call_id"], "call_bogus");
        if let Some(Ok(Message::Text(text))) = ws.next().await {
            panic!("nothing more is sent for the turn, got {text}");
        }
    });

    let (hears_tx, hears_rx) = mpsc::channel(16);
    let (says_tx, mut says_rx) = mpsc::channel(16);
    let arm = arm(url);
    let handle = tokio::spawn(async move { arm.run(secret(), setup(), hears_rx, says_tx).await });

    hears_tx.send(Input::Tell("anything".into())).await.unwrap();
    assert_eq!(
        recv_output(&mut says_rx).await,
        Output::Began { spoken: false }
    );
    assert_eq!(recv_output(&mut says_rx).await, Output::Done);

    drop(hears_tx);
    handle.await.unwrap().expect("run returns Ok(())");
    server.await.unwrap();
}

#[tokio::test]
async fn a_commit_while_a_tell_has_no_done_begins_not_spoken() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;

        assert_eq!(hear(&mut ws).await["type"], "conversation.item.create");
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        created(&mut ws, "resp_tell").await;

        speech_started(&mut ws).await;
        let cancel = hear(&mut ws).await;
        assert_eq!(cancel["type"], "response.cancel");
        assert_eq!(cancel["response_id"], "resp_tell");

        // Commit arrives before resp_tell's response.done: rule 2 fails closed.
        committed(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "response.create");

        done(&mut ws, "resp_tell", "cancelled", json!([])).await;
        answer(&mut ws, "resp_overlap", &[3, 4], "Noted.").await;

        // Once the Tell has its Done, the next commit begins a spoken turn.
        speech_started(&mut ws).await;
        committed(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        answer(&mut ws, "resp_spoken", &[5, 6], "Ready.").await;
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    hears
        .send(Input::Tell("[answer to \"q\"] done".into()))
        .await
        .unwrap();

    assert_eq!(
        recv_output(&mut says).await,
        Output::Began { spoken: false }
    );
    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    assert_eq!(
        recv_output(&mut says).await,
        Output::Began { spoken: false }
    );
    assert_eq!(recv_output(&mut says).await, Output::Done);
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![3, 4]));
    assert_eq!(recv_output(&mut says).await, Output::Spoke("Noted.".into()));
    assert_eq!(recv_output(&mut says).await, Output::Done);

    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    assert_eq!(recv_output(&mut says).await, Output::Began { spoken: true });
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![5, 6]));
    assert_eq!(recv_output(&mut says).await, Output::Spoke("Ready.".into()));
    assert_eq!(recv_output(&mut says).await, Output::Done);

    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_drop_mid_turn_reconnects_ends_the_turn_and_reseeds_a_fresh_session() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        let first = handshake(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "conversation.item.create");
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        answer(&mut ws, "resp_0", &[1], "Ready.").await;
        speech_started(&mut ws).await;
        committed(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        say(
            &mut ws,
            json!({
                "type": "conversation.item.input_audio_transcription.completed",
                "item_id": "item_u",
                "content_index": 0,
                "transcript": "Buy AAPL?"
            }),
        )
        .await;
        created(&mut ws, "resp_1").await;
        audio_delta(&mut ws, "resp_1", &[2, 3]).await;
        drop(ws);

        let mut ws = accept_with_auth(&listener).await;
        let second = handshake(&mut ws).await;
        assert_eq!(second, first, "the same session.update");
        let seed = hear(&mut ws).await;
        assert_eq!(seed["type"], "conversation.item.create");
        assert_eq!(seed["item"]["type"], "message");
        assert_eq!(seed["item"]["role"], "system");
        assert_eq!(seed["item"]["content"][0]["type"], "input_text");
        assert_eq!(
            seed["item"]["content"][0]["text"],
            "Earlier in this call:\nTaji: [answer to \"q\"] ready\nyou: Ready.\nuser: Buy AAPL?"
        );
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    hears
        .send(Input::Tell("[answer to \"q\"] ready".into()))
        .await
        .unwrap();
    assert_eq!(
        recv_output(&mut says).await,
        Output::Began { spoken: false }
    );
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![1]));
    assert_eq!(recv_output(&mut says).await, Output::Spoke("Ready.".into()));
    assert_eq!(recv_output(&mut says).await, Output::Done);
    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    assert_eq!(recv_output(&mut says).await, Output::Began { spoken: true });
    assert_eq!(
        recv_output(&mut says).await,
        Output::Heard("Buy AAPL?".into())
    );
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![2, 3]));
    assert_eq!(recv_output(&mut says).await, Output::Reconnecting);
    assert_eq!(recv_output(&mut says).await, Output::Done);
    assert_eq!(recv_output(&mut says).await, Output::Reconnected);
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_planned_swap_with_no_turn_running_emits_neither_output() {
    let (listener, url) = listen().await;
    let (swapped_tx, swapped_rx) = tokio::sync::oneshot::channel();

    let server = tokio::spawn(async move {
        let mut old = accept_with_auth(&listener).await;
        handshake(&mut old).await;
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        // The new session is set up before the old one closes.
        closed(&mut old).await;
        swapped_tx.send(()).unwrap();

        let item = hear(&mut ws).await;
        assert_eq!(item["item"]["role"], "user", "nothing to reseed");
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        answer(&mut ws, "resp_new", &[4], "Here.").await;
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start_with(
        OpenAi {
            swap_after: Duration::from_secs(1),
            ..arm(url)
        },
        setup(),
    );
    swapped_rx.await.unwrap();
    assert!(says.try_recv().is_err(), "no Reconnecting");
    hears
        .send(Input::Tell("[answer to \"q\"] new".into()))
        .await
        .unwrap();
    assert_eq!(
        recv_output(&mut says).await,
        Output::Began { spoken: false }
    );
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![4]));
    assert_eq!(recv_output(&mut says).await, Output::Spoke("Here.".into()));
    assert_eq!(recv_output(&mut says).await, Output::Done);
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_reconnect_replays_the_pre_roll_and_the_speech_before_new_audio() {
    let (listener, url) = listen().await;
    let before = vec![0x01u8; CHUNK_LEN];
    let during = vec![0x02u8; CHUNK_LEN];
    let after = vec![0x03u8; CHUNK_LEN];
    let before_b64 = STANDARD.encode(&before);
    let during_b64 = STANDARD.encode(&during);
    let after_b64 = STANDARD.encode(&after);

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        assert_eq!(hear(&mut ws).await["audio"], before_b64);
        speech_started(&mut ws).await;
        assert_eq!(hear(&mut ws).await["audio"], during_b64);
        drop(ws);

        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        let replayed = hear(&mut ws).await;
        assert_eq!(replayed["type"], "input_audio_buffer.append");
        assert_eq!(replayed["audio"], before_b64, "the pre-roll first");
        assert_eq!(hear(&mut ws).await["audio"], during_b64);
        assert_eq!(hear(&mut ws).await["audio"], after_b64);
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    hears.send(Input::Audio(before)).await.unwrap();
    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    hears.send(Input::Audio(during)).await.unwrap();
    assert_eq!(recv_output(&mut says).await, Output::Reconnecting);
    hears.send(Input::Audio(after)).await.unwrap();
    assert_eq!(recv_output(&mut says).await, Output::Reconnected);
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_request_committed_but_unanswered_is_replayed_and_left_out_of_the_reseed() {
    let (listener, url) = listen().await;
    let before = vec![0x01u8; CHUNK_LEN];
    let during = vec![0x02u8; CHUNK_LEN];
    let before_b64 = STANDARD.encode(&before);
    let during_b64 = STANDARD.encode(&during);

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "conversation.item.create");
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        answer(&mut ws, "resp_0", &[1], "Ready.").await;
        assert_eq!(hear(&mut ws).await["audio"], before_b64);
        speech_started(&mut ws).await;
        assert_eq!(hear(&mut ws).await["audio"], during_b64);
        committed(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        say(
            &mut ws,
            json!({
                "type": "conversation.item.input_audio_transcription.completed",
                "item_id": "item_u",
                "content_index": 0,
                "transcript": "Buy AAPL?"
            }),
        )
        .await;
        created(&mut ws, "resp_1").await;
        drop(ws);

        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        let seed = hear(&mut ws).await;
        assert_eq!(
            seed["item"]["content"][0]["text"],
            "Earlier in this call:\nTaji: [answer to \"q\"] ready\nyou: Ready.",
            "the replayed request is heard again, not read"
        );
        assert_eq!(hear(&mut ws).await["audio"], before_b64);
        assert_eq!(hear(&mut ws).await["audio"], during_b64);
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    hears
        .send(Input::Tell("[answer to \"q\"] ready".into()))
        .await
        .unwrap();
    assert_eq!(
        recv_output(&mut says).await,
        Output::Began { spoken: false }
    );
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![1]));
    assert_eq!(recv_output(&mut says).await, Output::Spoke("Ready.".into()));
    assert_eq!(recv_output(&mut says).await, Output::Done);
    hears.send(Input::Audio(before)).await.unwrap();
    assert_eq!(recv_output(&mut says).await, Output::Interrupted);
    hears.send(Input::Audio(during)).await.unwrap();
    assert_eq!(recv_output(&mut says).await, Output::Began { spoken: true });
    assert_eq!(
        recv_output(&mut says).await,
        Output::Heard("Buy AAPL?".into())
    );
    assert_eq!(recv_output(&mut says).await, Output::Reconnecting);
    assert_eq!(recv_output(&mut says).await, Output::Done);
    assert_eq!(recv_output(&mut says).await, Output::Reconnected);
    finish(hears, says, handle).await;
    server.await.unwrap();
}

#[tokio::test]
async fn sessions_that_open_then_drop_walk_the_reconnect_waits_then_end() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        drop(ws);
        let mut gaps = Vec::new();
        for _ in 0..RECONNECT_WAITS.len() {
            let dropped = tokio::time::Instant::now();
            let mut ws = accept_with_auth(&listener).await;
            gaps.push(dropped.elapsed());
            handshake(&mut ws).await;
            drop(ws);
        }
        // Each reconnect waits the next of `RECONNECT_WAITS`.
        for (gap, wait) in gaps.iter().zip(&RECONNECT_WAITS) {
            assert!(*gap >= *wait, "gaps {gaps:?}");
        }
        listener
    });

    let (_hears, mut says, handle) = start(url);
    match handle.await.unwrap() {
        Err(Failed::Unreached(_)) => {}
        other => panic!("expected Unreached, got {other:?}"),
    }
    for _ in 0..RECONNECT_WAITS.len() {
        assert_eq!(says.recv().await, Some(Output::Reconnecting));
        assert_eq!(says.recv().await, Some(Output::Reconnected));
    }
    assert_eq!(says.recv().await, Some(Output::Reconnecting));
    assert_eq!(says.recv().await, None);
    let listener = server.await.unwrap();
    assert!(
        listener.accept().now_or_never().is_none(),
        "no connection after the last wait"
    );
}

#[tokio::test]
async fn a_key_refused_on_reconnect_is_not_retried() {
    let (listener, url) = listen().await;

    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        drop(ws);
        let (tcp, _) = listener.accept().await.unwrap();
        assert!(accept_hdr_async(tcp, refuse_the_key).await.is_err());
        listener
    });

    let (_hears, mut says, handle) = start(url);
    assert_eq!(recv_output(&mut says).await, Output::Reconnecting);
    match handle.await.unwrap() {
        Err(Failed::Word(word)) => assert_eq!(word, "invalid_key"),
        other => panic!("expected invalid_key, got {other:?}"),
    }
    assert_eq!(says.recv().await, None, "no Reconnected");
    let listener = server.await.unwrap();
    assert!(
        listener.accept().now_or_never().is_none(),
        "no third connection"
    );
}

/// A barge-in over `resp_1`, whose audio is `pcm_len` bytes.
async fn barge_in_over(ws: &mut ServerWs, pcm_len: usize) {
    speech_started(ws).await;
    committed(ws).await;
    assert_eq!(hear(ws).await["type"], "response.create");
    created(ws, "resp_1").await;
    audio_delta(ws, "resp_1", &vec![7u8; pcm_len]).await;
    speech_started(ws).await;
    assert_eq!(hear(ws).await["type"], "response.cancel");
}

async fn through_the_barge_in(says: &mut mpsc::Receiver<Output>) {
    assert_eq!(recv_output(says).await, Output::Interrupted);
    assert_eq!(recv_output(says).await, Output::Began { spoken: true });
    assert!(matches!(recv_output(says).await, Output::Audio(_)));
    assert_eq!(recv_output(says).await, Output::Interrupted);
}

/// What the arm sends after `Played { ms }` over a barge-in on `pcm_len` bytes of audio.
async fn after_played(pcm_len: usize, ms: u32) -> Option<Value> {
    let (listener, url) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        barge_in_over(&mut ws, pcm_len).await;
        match ws.next().await {
            Some(Ok(Message::Text(text))) => Some(serde_json::from_str(text.as_str()).unwrap()),
            _ => None,
        }
    });

    let (hears, mut says, handle) = start(url);
    through_the_barge_in(&mut says).await;
    hears.send(Input::Played { ms }).await.unwrap();
    finish(hears, says, handle).await;
    server.await.unwrap()
}

#[tokio::test]
async fn played_after_a_barge_in_truncates_the_cut_item_at_the_played_ms() {
    // 1 s of audio: 48,000 bytes.
    let truncate = after_played(48_000, 500).await.expect("a truncate");
    assert_eq!(truncate["type"], "conversation.item.truncate");
    assert_eq!(truncate["item_id"], "item_resp_1");
    assert_eq!(truncate["content_index"], 0);
    assert_eq!(truncate["audio_end_ms"], 500);
}

#[tokio::test]
async fn played_to_the_end_of_the_received_audio_sends_no_truncate() {
    for ms in [1_000, 1_500] {
        assert_eq!(
            after_played(48_000, ms).await,
            None,
            "Played {{ ms: {ms} }}"
        );
    }
}

#[tokio::test]
async fn played_with_nothing_cut_sends_nothing() {
    let (listener, url) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept_with_auth(&listener).await;
        handshake(&mut ws).await;
        assert_eq!(hear(&mut ws).await["type"], "conversation.item.create");
        assert_eq!(hear(&mut ws).await["type"], "response.create");
        answer(&mut ws, "resp_0", &[1, 2], "Ready.").await;
        closed(&mut ws).await;
    });

    let (hears, mut says, handle) = start(url);
    hears.send(Input::Tell("hi".into())).await.unwrap();
    assert_eq!(
        recv_output(&mut says).await,
        Output::Began { spoken: false }
    );
    assert_eq!(recv_output(&mut says).await, Output::Audio(vec![1, 2]));
    assert_eq!(recv_output(&mut says).await, Output::Spoke("Ready.".into()));
    assert_eq!(recv_output(&mut says).await, Output::Done);
    hears.send(Input::Played { ms: 500 }).await.unwrap();
    finish(hears, says, handle).await;
    server.await.unwrap();
}
