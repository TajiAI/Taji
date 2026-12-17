//! Scripted tests for `taji-gemini` against a local `tokio-tungstenite` server
//! replaying Gemini Live `BidiGenerateContent` message sequences.

use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use taji_gemini::{Gemini, MODEL};
use taji_plugin::voice::{Failed, Format, Input, Output, Secret, Setup, Tool, Voice};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{
    ErrorResponse, Request as WsRequest, Response as WsResponse,
};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::{WebSocketStream, accept_hdr_async};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

type ServerWs = WebSocketStream<TcpStream>;

/// A wait ends on an event; this only ends a hang.
const HANG: Duration = Duration::from_secs(60);

const TEST_KEY: &str = "AIza-test-secret-key";
const LIVE_PATH: &str =
    "/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent";

fn secret() -> Secret {
    Secret::from([("key".to_string(), TEST_KEY.to_string())])
}

fn setup() -> Setup {
    Setup {
        voice: "Kore".into(),
        vocabulary: Vec::new(),
        instructions: "Speak briefly and call dispatch tools.".into(),
    }
}

fn pcm() -> Vec<u8> {
    vec![0x11u8; 1_280]
}

async fn listen() -> (TcpListener, Gemini) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let arm = Gemini {
        live: format!("ws://{addr}{LIVE_PATH}"),
        models: format!("http://{addr}/v1beta/models"),
        ..Gemini::default()
    };
    (listener, arm)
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

/// Nothing more arrives before the client closes.
async fn hear_close(ws: &mut ServerWs) {
    match ws.next().await {
        Some(Ok(Message::Close(_))) | None => {}
        other => panic!("expected close, got {other:?}"),
    }
}

// `tokio-tungstenite`'s `Callback` trait fixes the error type to `ErrorResponse`.
#[allow(clippy::result_large_err)]
async fn accept(listener: &TcpListener) -> ServerWs {
    let (tcp, _) = listener.accept().await.unwrap();
    accept_hdr_async(
        tcp,
        |req: &WsRequest, resp: WsResponse| -> Result<WsResponse, ErrorResponse> {
            assert_eq!(req.uri().path(), LIVE_PATH);
            assert_eq!(req.uri().query(), Some(format!("key={TEST_KEY}").as_str()));
            Ok(resp)
        },
    )
    .await
    .unwrap()
}

/// Reads `setup`, answers `setupComplete`, returns the setup body.
async fn handshake(ws: &mut ServerWs) -> Value {
    let setup = hear(ws).await;
    say(ws, json!({ "setupComplete": {} })).await;
    setup["setup"].clone()
}

/// One chunk of the open microphone.
async fn hear_audio(ws: &mut ServerWs) {
    assert_eq!(
        hear(ws).await,
        json!({ "realtimeInput": {
            "audio": { "data": STANDARD.encode(pcm()), "mimeType": "audio/pcm;rate=16000" }
        } })
    );
}

fn audio(bytes: &[u8]) -> Value {
    json!({ "serverContent": { "modelTurn": { "parts": [{
        "inlineData": { "mimeType": "audio/pcm;rate=24000", "data": STANDARD.encode(bytes) }
    }] } } })
}

fn turn_complete() -> Value {
    json!({ "serverContent": { "turnComplete": true } })
}

async fn speak(tx: &mpsc::Sender<Input>) {
    tx.send(Input::Audio(pcm())).await.unwrap();
}

const SPOKEN: Output = Output::Began { spoken: true };
const TOLD: Output = Output::Began { spoken: false };

fn client_content(text: &str) -> Value {
    json!({ "clientContent": {
        "turns": [{ "role": "user", "parts": [{ "text": text }] }],
        "turnComplete": true,
    } })
}

async fn recv_output(rx: &mut mpsc::Receiver<Output>) -> Output {
    tokio::time::timeout(HANG, rx.recv())
        .await
        .expect("timed out waiting for Output")
        .expect("says channel closed")
}

type Run = tokio::task::JoinHandle<Result<(), Failed>>;

fn start(arm: Gemini) -> (mpsc::Sender<Input>, mpsc::Receiver<Output>, Run) {
    start_as(arm, setup())
}

fn start_as(arm: Gemini, setup: Setup) -> (mpsc::Sender<Input>, mpsc::Receiver<Output>, Run) {
    let (hears_tx, hears_rx) = mpsc::channel(16);
    let (says_tx, says_rx) = mpsc::channel(16);
    let run = tokio::spawn(async move { arm.run(secret(), setup, hears_rx, says_tx).await });
    (hears_tx, says_rx, run)
}

#[test]
fn metadata_and_default_urls() {
    let arm = Gemini::default();
    assert_eq!(arm.id(), "gemini");
    assert_eq!(arm.name(), "Gemini");
    assert_eq!(arm.fields(), ["key"]);
    assert_eq!(
        arm.format(),
        Format {
            input_hz: 16_000,
            output_hz: 24_000
        }
    );
    assert_eq!(
        arm.live,
        format!("wss://generativelanguage.googleapis.com{LIVE_PATH}")
    );
    assert_eq!(
        arm.models,
        "https://generativelanguage.googleapis.com/v1beta/models"
    );
}

#[test]
fn the_voices_list_kore_first_each_with_google_s_descriptor() {
    let voices = Gemini::default().voices();
    let listed: Vec<(&str, Option<&str>)> = voices.iter().map(|v| (v.id, v.tone)).collect();
    assert_eq!(
        listed,
        [
            ("Kore", Some("Firm")),
            ("Charon", Some("Informative")),
            ("Sulafat", Some("Warm")),
            ("Iapetus", Some("Clear")),
            ("Erinome", Some("Clear")),
            ("Schedar", Some("Even")),
            ("Vindemiatrix", Some("Gentle")),
            ("Achird", Some("Friendly")),
            ("Puck", Some("Upbeat")),
        ]
    );
    assert!(voices.iter().all(|v| v.id == v.name));
}

#[tokio::test]
async fn the_setup_carries_the_chosen_voice_and_the_vocabulary() {
    let (listener, arm) = listen().await;
    let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        let setup = handshake(&mut ws).await;
        assert_eq!(
            setup["generationConfig"]["speechConfig"]["voiceConfig"]["prebuiltVoiceConfig"]["voiceName"],
            "Puck"
        );
        assert_eq!(
            setup["inputAudioTranscription"],
            json!({ "customVocabulary": ["AAPL", "NVDA"] })
        );
        seen_tx.send(()).unwrap();
        hear_close(&mut ws).await;
    });

    let (tx, rx, run) = start_as(
        arm,
        Setup {
            voice: "Puck".into(),
            vocabulary: vec!["AAPL".into(), "NVDA".into()],
            ..setup()
        },
    );
    seen_rx.await.unwrap();
    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    drop(rx);
    server.await.unwrap();
}

#[tokio::test]
async fn the_setup_leaves_turn_detection_to_google_and_a_spoken_turn_begins_spoken() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        let setup = handshake(&mut ws).await;
        assert_eq!(setup["model"], format!("models/{MODEL}"));
        assert_eq!(
            setup["generationConfig"],
            json!({
                "responseModalities": ["AUDIO"],
                "speechConfig": { "voiceConfig": { "prebuiltVoiceConfig": { "voiceName": "Kore" } } }
            })
        );
        assert_eq!(
            setup["systemInstruction"],
            json!({ "parts": [{ "text": "Speak briefly and call dispatch tools." }] })
        );
        assert!(setup.get("realtimeInputConfig").is_none(), "{setup}");
        assert_eq!(setup["inputAudioTranscription"], json!({}));
        assert_eq!(setup["outputAudioTranscription"], json!({}));
        assert_eq!(setup["sessionResumption"], json!({}));
        assert_eq!(
            setup["contextWindowCompression"],
            json!({ "slidingWindow": {} })
        );
        let tools = setup["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        let names: Vec<&str> = tools[0]["functionDeclarations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, Tool::ALL.map(Tool::name));
        for declaration in tools[0]["functionDeclarations"].as_array().unwrap() {
            assert_eq!(declaration["behavior"], "BLOCKING", "{declaration}");
        }
        assert_eq!(
            tools[0]["functionDeclarations"][0]["parametersJsonSchema"],
            Tool::Send.parameters()
        );

        hear_audio(&mut ws).await;
        say(
            &mut ws,
            json!({ "serverContent": { "inputTranscription": { "text": "What is AAPL?" } } }),
        )
        .await;
        say(&mut ws, audio(&[50, 60, 70, 80])).await;
        say(
            &mut ws,
            json!({ "serverContent": { "outputTranscription": { "text": "Checking now." } } }),
        )
        .await;
        say(
            &mut ws,
            json!({ "serverContent": { "generationComplete": true } }),
        )
        .await;
        say(&mut ws, turn_complete()).await;
        // A `turnComplete` with no turn live ends nothing.
        say(&mut ws, turn_complete()).await;
        say(&mut ws, audio(&[1])).await;
        say(&mut ws, turn_complete()).await;
        hear_close(&mut ws).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Heard("What is AAPL?".into())
    );
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Audio(vec![50, 60, 70, 80])
    );
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Spoke("Checking now.".into())
    );
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![1]));
    assert_eq!(recv_output(&mut rx).await, Output::Done);

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    assert!(rx.recv().await.is_none());
    server.await.unwrap();
}

#[tokio::test]
async fn a_tool_call_is_answered_in_one_tool_response_and_its_turn_complete_is_held() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        handshake(&mut ws).await;
        hear_audio(&mut ws).await;
        say(&mut ws, two_calls()).await;
        // A `turnComplete` before the results must not end the turn.
        say(&mut ws, turn_complete()).await;
        // Behind the early `turnComplete` on the same socket: heard only once it has been read.
        say(&mut ws, input_heard("marker")).await;

        let reply = hear(&mut ws).await;
        assert_eq!(
            reply,
            json!({ "toolResponse": { "functionResponses": [
                { "id": "fc_1", "name": "open_desk", "response": { "result": "Opened Main." } },
                { "id": "fc_2", "name": "send", "response": { "error": "Not sent. Do not say it happened." } },
            ] } })
        );
        say(
            &mut ws,
            json!({ "serverContent": { "outputTranscription": { "text": "Opened Main." } } }),
        )
        .await;
        say(&mut ws, turn_complete()).await;
        hear_close(&mut ws).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Call {
            id: "fc_1".into(),
            tool: Tool::OpenDesk,
            arguments: json!({ "name": "Main" }),
        }
    );
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Call {
            id: "fc_2".into(),
            tool: Tool::Send,
            arguments: json!({ "text": "check AAPL" }),
        }
    );
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Heard("marker".into()),
        "Done never comes between a Call and its Result"
    );

    tx.send(Input::Result {
        call: "fc_1".into(),
        output: "Opened Main.".into(),
    })
    .await
    .unwrap();
    tx.send(Input::Result {
        call: "fc_2".into(),
        output: json!({ "error": "Not sent. Do not say it happened." }).to_string(),
    })
    .await
    .unwrap();
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Spoke("Opened Main.".into())
    );
    assert_eq!(recv_output(&mut rx).await, Output::Done);

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    server.await.unwrap();
}

#[tokio::test]
async fn speech_over_an_answer_interrupts_it_and_drops_the_cut_turns_output() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        handshake(&mut ws).await;
        hear_audio(&mut ws).await;
        say(&mut ws, audio(&[1, 2])).await;
        // The user speaks over it.
        hear_audio(&mut ws).await;
        say(&mut ws, json!({ "serverContent": { "interrupted": true } })).await;
        // The cut turn's late output, then its end.
        say(&mut ws, audio(&[9, 9])).await;
        say(
            &mut ws,
            json!({ "serverContent": { "outputTranscription": { "text": "dropped" } } }),
        )
        .await;
        say(&mut ws, turn_complete()).await;
        // The answer to the speech.
        say(&mut ws, audio(&[42, 43])).await;
        say(&mut ws, turn_complete()).await;
        hear_close(&mut ws).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![1, 2]));
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, Output::Interrupted);
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![42, 43]));
    assert_eq!(recv_output(&mut rx).await, Output::Done);

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    assert!(rx.recv().await.is_none());
    server.await.unwrap();
}

#[tokio::test]
async fn speech_while_calls_wait_cuts_the_turn_and_a_late_result_sends_nothing() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        handshake(&mut ws).await;
        hear_audio(&mut ws).await;
        say(&mut ws, two_calls()).await;
        hear_audio(&mut ws).await;
        // The server discards the waiting calls itself: the arm answers none.
        say(&mut ws, json!({ "serverContent": { "interrupted": true } })).await;
        say(
            &mut ws,
            json!({ "toolCallCancellation": { "ids": ["fc_1", "fc_2"] } }),
        )
        .await;
        say(&mut ws, turn_complete()).await;
        say(&mut ws, audio(&[42])).await;
        say(&mut ws, turn_complete()).await;
        hear_close(&mut ws).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert!(matches!(recv_output(&mut rx).await, Output::Call { .. }));
    assert!(matches!(recv_output(&mut rx).await, Output::Call { .. }));
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, Output::Interrupted);
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![42]));
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    // The session ran fc_1 before the cut; its Result lands and sends nothing.
    tx.send(Input::Result {
        call: "fc_1".into(),
        output: "Opened Main.".into(),
    })
    .await
    .unwrap();

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    assert!(rx.recv().await.is_none());
    server.await.unwrap();
}

#[tokio::test]
async fn a_tell_begins_a_told_turn_with_client_content() {
    let (listener, arm) = listen().await;
    let text = "[answer to \"q\"] AAPL is 200.";
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        handshake(&mut ws).await;
        assert_eq!(hear(&mut ws).await, client_content(text));
        say(&mut ws, audio(&[7, 8])).await;
        say(
            &mut ws,
            json!({ "serverContent": { "outputTranscription": { "text": "Apple is 200." } } }),
        )
        .await;
        say(&mut ws, turn_complete()).await;
        hear_close(&mut ws).await;
    });

    let (tx, mut rx, run) = start(arm);
    tx.send(Input::Tell(text.into())).await.unwrap();
    assert_eq!(recv_output(&mut rx).await, TOLD);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![7, 8]));
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Spoke("Apple is 200.".into())
    );
    assert_eq!(recv_output(&mut rx).await, Output::Done);

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    server.await.unwrap();
}

#[tokio::test]
async fn a_tell_during_a_running_turn_and_speech_waits_for_that_turns_done() {
    let (listener, arm) = listen().await;
    let (spoke_tx, spoke_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        handshake(&mut ws).await;
        hear_audio(&mut ws).await;
        say(&mut ws, audio(&[1])).await;
        // The Tell came before this audio: it was held.
        hear_audio(&mut ws).await;
        say(&mut ws, json!({ "serverContent": { "interrupted": true } })).await;
        // Still held while the cut turn runs.
        hear_audio(&mut ws).await;
        spoke_tx.send(()).unwrap();
        say(&mut ws, turn_complete()).await;
        assert_eq!(
            hear(&mut ws).await,
            client_content("[answer to \"q\"] later")
        );
        say(&mut ws, audio(&[7])).await;
        say(&mut ws, turn_complete()).await;
        hear_close(&mut ws).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![1]));
    tx.send(Input::Tell("[answer to \"q\"] later".into()))
        .await
        .unwrap();
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, Output::Interrupted);
    speak(&tx).await;
    spoke_rx.await.unwrap();
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    assert_eq!(recv_output(&mut rx).await, TOLD);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![7]));
    assert_eq!(recv_output(&mut rx).await, Output::Done);

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    server.await.unwrap();
}

#[tokio::test]
async fn a_go_away_ends_a_told_turn_waiting_on_a_call_and_the_next_turn_is_spoken() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        assert_eq!(
            hear(&mut first).await,
            client_content("[answer to \"q\"] go")
        );
        say(
            &mut first,
            json!({ "toolCall": { "functionCalls": [
                { "id": "fc_lost", "name": "send", "args": { "text": "buy" } },
            ] } }),
        )
        .await;
        say(&mut first, json!({ "goAway": { "timeLeft": "1s" } })).await;
        let mut second = accept(&listener).await;
        handshake(&mut second).await;
        say(&mut second, audio(&[5])).await;
        say(&mut second, turn_complete()).await;
        // The lost call's Result sends nothing on the new connection.
        hear_close(&mut second).await;
    });

    let (tx, mut rx, run) = start(arm);
    tx.send(Input::Tell("[answer to \"q\"] go".into()))
        .await
        .unwrap();
    assert_eq!(recv_output(&mut rx).await, TOLD);
    assert!(matches!(recv_output(&mut rx).await, Output::Call { .. }));
    assert_eq!(recv_output(&mut rx).await, Output::Reconnecting);
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    assert_eq!(recv_output(&mut rx).await, Output::Reconnected);
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![5]));
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    tx.send(Input::Result {
        call: "fc_lost".into(),
        output: "Sent.".into(),
    })
    .await
    .unwrap();

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    server.await.unwrap();
}

#[tokio::test]
async fn a_cancelled_call_gets_no_tool_response() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        handshake(&mut ws).await;
        hear_audio(&mut ws).await;
        say(
            &mut ws,
            json!({ "toolCall": { "functionCalls": [
                { "id": "fc_late", "name": "send", "args": { "text": "price" } },
            ] } }),
        )
        .await;
        say(
            &mut ws,
            json!({ "toolCallCancellation": { "ids": ["fc_late"] } }),
        )
        .await;
        say(&mut ws, turn_complete()).await;
        // The cancelled call's Result sends nothing.
        hear_close(&mut ws).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert!(matches!(recv_output(&mut rx).await, Output::Call { .. }));
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    tx.send(Input::Result {
        call: "fc_late".into(),
        output: "Sent.".into(),
    })
    .await
    .unwrap();

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    assert!(rx.recv().await.is_none());
    server.await.unwrap();
}

fn two_calls() -> Value {
    json!({ "toolCall": { "functionCalls": [
        { "id": "fc_1", "name": "open_desk", "args": { "name": "Main" } },
        { "id": "fc_2", "name": "send", "args": { "text": "check AAPL" } },
    ] } })
}

/// The interrupted answer, in either order: the arm's pending set has none.
fn answers_interrupted(frame: &Value) {
    let mut responses = frame["toolResponse"]["functionResponses"]
        .as_array()
        .unwrap_or_else(|| panic!("a toolResponse, got {frame}"))
        .clone();
    responses.sort_by_key(|r| r["id"].as_str().unwrap().to_string());
    assert_eq!(
        responses,
        [
            json!({ "id": "fc_1", "name": "open_desk", "response": { "error": "The user interrupted." } }),
            json!({ "id": "fc_2", "name": "send", "response": { "error": "The user interrupted." } }),
        ]
    );
}

#[tokio::test]
async fn a_cut_while_calls_wait_answers_them_and_emits_no_interrupted() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        handshake(&mut ws).await;
        hear_audio(&mut ws).await;
        say(&mut ws, two_calls()).await;
        answers_interrupted(&hear(&mut ws).await);
        say(&mut ws, audio(&[9, 9])).await;
        say(&mut ws, turn_complete()).await;
        // The late Result of fc_1 sends nothing.
        hear_close(&mut ws).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert!(matches!(recv_output(&mut rx).await, Output::Call { .. }));
    assert!(matches!(recv_output(&mut rx).await, Output::Call { .. }));
    // The session runs fc_1, queues fc_2, and its cut drops fc_2 unrun.
    tx.send(Input::Cut).await.unwrap();
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    tx.send(Input::Result {
        call: "fc_1".into(),
        output: "Opened Main.".into(),
    })
    .await
    .unwrap();

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    assert!(rx.recv().await.is_none());
    server.await.unwrap();
}

#[tokio::test]
async fn an_unknown_tool_is_answered_with_an_error_and_emits_no_call() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        handshake(&mut ws).await;
        hear(&mut ws).await;
        say(
            &mut ws,
            json!({ "toolCall": { "functionCalls": [
                { "id": "fc_bogus", "name": "trade_now", "args": {} },
            ] } }),
        )
        .await;
        assert_eq!(
            hear(&mut ws).await,
            json!({ "toolResponse": { "functionResponses": [
                { "id": "fc_bogus", "name": "trade_now", "response": { "error": "Unknown tool." } },
            ] } })
        );
        say(&mut ws, turn_complete()).await;
        hear_close(&mut ws).await;
    });

    let (tx, mut rx, run) = start(arm);
    tx.send(Input::Tell("anything".into())).await.unwrap();
    assert_eq!(recv_output(&mut rx).await, TOLD);
    assert_eq!(recv_output(&mut rx).await, Output::Done);

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    server.await.unwrap();
}

#[tokio::test]
async fn a_session_outlives_one_go_away_with_its_context() {
    let (listener, arm) = listen().await;
    let (resumed_tx, resumed_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        assert_eq!(handshake(&mut first).await["sessionResumption"], json!({}));
        say(
            &mut first,
            json!({ "sessionResumptionUpdate": { "newHandle": "h1", "resumable": true } }),
        )
        .await;
        hear_audio(&mut first).await;
        say(
            &mut first,
            json!({ "sessionResumptionUpdate": { "newHandle": "", "resumable": false } }),
        )
        .await;
        say(&mut first, audio(&[3, 4])).await;
        say(&mut first, turn_complete()).await;
        say(
            &mut first,
            json!({ "sessionResumptionUpdate": { "newHandle": "h2", "resumable": true } }),
        )
        .await;
        say(&mut first, json!({ "goAway": { "timeLeft": "10s" } })).await;

        let mut second = accept(&listener).await;
        let setup = handshake(&mut second).await;
        assert_eq!(setup["sessionResumption"], json!({ "handle": "h2" }));
        assert_eq!(
            setup["systemInstruction"]["parts"][0]["text"],
            "Speak briefly and call dispatch tools."
        );
        hear_close(&mut first).await;
        resumed_tx.send(()).unwrap();

        // The microphone carries on: audio is the new connection's first frame.
        hear_audio(&mut second).await;
        say(
            &mut second,
            json!({ "toolCall": { "functionCalls": [
                { "id": "fc_after", "name": "read", "args": {} },
            ] } }),
        )
        .await;
        assert_eq!(
            hear(&mut second).await,
            json!({ "toolResponse": { "functionResponses": [
                { "id": "fc_after", "name": "read", "response": { "working": false } },
            ] } })
        );
        say(&mut second, audio(&[5, 6])).await;
        say(&mut second, turn_complete()).await;
        hear_close(&mut second).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![3, 4]));
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    resumed_rx.await.unwrap();

    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Call {
            id: "fc_after".into(),
            tool: Tool::Read,
            arguments: json!({}),
        }
    );
    tx.send(Input::Result {
        call: "fc_after".into(),
        output: json!({ "working": false }).to_string(),
    })
    .await
    .unwrap();
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![5, 6]));
    assert_eq!(recv_output(&mut rx).await, Output::Done);

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    server.await.unwrap();
}

#[tokio::test]
async fn a_go_away_mid_turn_emits_reconnecting_done_reconnected_and_drops_its_call() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        hear_audio(&mut first).await;
        say(
            &mut first,
            json!({ "toolCall": { "functionCalls": [
                { "id": "fc_lost", "name": "send", "args": { "text": "price" } },
            ] } }),
        )
        .await;
        say(&mut first, json!({ "goAway": { "timeLeft": "1s" } })).await;
        let mut second = accept(&listener).await;
        // No handle was resumable yet: a fresh session.
        assert_eq!(handshake(&mut second).await["sessionResumption"], json!({}));
        // The lost call's Result sends no tool response on the new connection.
        hear_close(&mut second).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert!(matches!(recv_output(&mut rx).await, Output::Call { .. }));
    assert_eq!(recv_output(&mut rx).await, Output::Reconnecting);
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    assert_eq!(recv_output(&mut rx).await, Output::Reconnected);
    tx.send(Input::Result {
        call: "fc_lost".into(),
        output: "Sent.".into(),
    })
    .await
    .unwrap();

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    assert!(rx.recv().await.is_none());
    server.await.unwrap();
}

#[tokio::test]
async fn a_go_away_with_no_turn_running_emits_neither_output() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        say(&mut first, json!({ "goAway": { "timeLeft": "10s" } })).await;
        let mut second = accept(&listener).await;
        handshake(&mut second).await;
        say(&mut second, input_heard("after")).await;
        hear_close(&mut second).await;
    });

    let (tx, mut rx, run) = start(arm);
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Heard("after".into()),
        "an unseen swap says nothing"
    );

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    assert!(rx.recv().await.is_none());
    server.await.unwrap();
}

fn input_heard(text: &str) -> Value {
    json!({ "serverContent": { "inputTranscription": { "text": text } } })
}

/// Awaits a server task, failing instead of hanging when it never finishes.
async fn finish(server: tokio::task::JoinHandle<()>) {
    tokio::time::timeout(HANG, server)
        .await
        .expect("server script finished")
        .unwrap();
}

/// Fails when a connection arrives before `until` fires.
async fn no_connection_until(listener: &TcpListener, until: oneshot::Receiver<()>, why: &str) {
    tokio::select! {
        _ = until => {}
        _ = listener.accept() => panic!("{why}"),
    }
}

/// While neither `quiet` nor `timeLeft` can run out, the old socket keeps serving the
/// microphone and no new connection is made.
#[tokio::test]
async fn a_go_away_during_input_transcription_keeps_the_old_socket_serving() {
    let (listener, mut arm) = listen().await;
    arm.quiet = HANG;
    let (read_tx, read_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        say(&mut first, input_heard("buy")).await;
        say(&mut first, json!({ "goAway": { "timeLeft": "3600s" } })).await;
        // The old socket keeps serving the microphone.
        hear_audio(&mut first).await;
        // Behind the `goAway` and the audio: heard only once the client has weighed both.
        say(&mut first, input_heard("more")).await;
        no_connection_until(&listener, read_rx, "swapped before a quiet second").await;
        hear_close(&mut first).await;
    });

    let (tx, mut rx, run) = start(arm);
    assert_eq!(recv_output(&mut rx).await, Output::Heard("buy".into()));
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, Output::Heard("more".into()));
    read_tx.send(()).unwrap();
    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    finish(server).await;
}

/// With input transcription heard, the swap comes `quiet` after the last of it, never sooner.
#[tokio::test]
async fn a_go_away_during_input_transcription_swaps_once_quiet() {
    let (listener, mut arm) = listen().await;
    arm.quiet = Duration::from_millis(200);
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        say(&mut first, input_heard("buy")).await;
        let last_input = Instant::now();
        say(&mut first, json!({ "goAway": { "timeLeft": "3600s" } })).await;

        let mut second = accept(&listener).await;
        assert!(
            last_input.elapsed() >= Duration::from_millis(200),
            "swapped before a quiet second"
        );
        handshake(&mut second).await;
        hear_close(&mut first).await;
        say(&mut second, input_heard("after")).await;
        hear_close(&mut second).await;
    });

    let (tx, mut rx, run) = start(arm);
    assert_eq!(recv_output(&mut rx).await, Output::Heard("buy".into()));
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Heard("after".into()),
        "an unseen swap says nothing"
    );

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    finish(server).await;
}

#[tokio::test]
async fn a_go_away_with_its_time_nearly_spent_swaps_mid_speech() {
    let (listener, mut arm) = listen().await;
    arm.quiet = Duration::from_secs(60);
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        say(&mut first, input_heard("buy")).await;
        let sent = Instant::now();
        // 5 s of `timeLeft` remain after half a second.
        say(&mut first, json!({ "goAway": { "timeLeft": "5.5s" } })).await;
        let mut second = accept(&listener).await;
        assert!(
            sent.elapsed() >= Duration::from_millis(500),
            "swapped before the time ran down"
        );
        handshake(&mut second).await;
        hear_close(&mut first).await;
        say(&mut second, input_heard("after")).await;
        hear_close(&mut second).await;
    });

    let (tx, mut rx, run) = start(arm);
    assert_eq!(recv_output(&mut rx).await, Output::Heard("buy".into()));
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Heard("after".into()),
        "an unseen swap says nothing"
    );

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    finish(server).await;
}

#[tokio::test]
async fn a_go_away_during_a_turn_waits_for_its_done_and_then_swaps_unseen() {
    let (listener, arm) = listen().await;
    let (read_tx, read_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        hear_audio(&mut first).await;
        say(&mut first, audio(&[1])).await;
        say(&mut first, json!({ "goAway": { "timeLeft": "10s" } })).await;
        // Behind the `goAway`: heard only once the client has weighed it and kept the socket.
        say(&mut first, input_heard("marker")).await;
        no_connection_until(&listener, read_rx, "swapped with a turn running").await;
        say(&mut first, turn_complete()).await;
        let mut second = accept(&listener).await;
        handshake(&mut second).await;
        hear_close(&mut first).await;
        say(&mut second, input_heard("after")).await;
        hear_close(&mut second).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![1]));
    assert_eq!(recv_output(&mut rx).await, Output::Heard("marker".into()));
    read_tx.send(()).unwrap();
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    assert_eq!(
        recv_output(&mut rx).await,
        Output::Heard("after".into()),
        "a swap after the turn is unseen"
    );

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    finish(server).await;
}

#[tokio::test]
async fn an_open_that_succeeds_and_closes_again_walks_the_reconnect_waits() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        say(&mut first, handle_update("h1")).await;
        first.close(None).await.unwrap();
        let closed_first = Instant::now();

        let mut second = accept(&listener).await;
        let opened_second = Instant::now();
        handshake(&mut second).await;
        second.close(None).await.unwrap();
        let closed_second = Instant::now();

        let mut third = accept(&listener).await;
        let opened_third = Instant::now();
        handshake(&mut third).await;
        hear_close(&mut third).await;
        (opened_second - closed_first, opened_third - closed_second)
    });

    let (tx, mut rx, run) = start(arm);
    for _ in 0..2 {
        assert_eq!(recv_output(&mut rx).await, Output::Reconnecting);
        assert_eq!(recv_output(&mut rx).await, Output::Reconnected);
    }
    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    let (first_gap, second_gap) = tokio::time::timeout(HANG, server)
        .await
        .expect("server script finished")
        .unwrap();
    assert!(first_gap >= Duration::from_millis(500), "{first_gap:?}");
    assert!(second_gap >= Duration::from_secs(1), "{second_gap:?}");
}

/// One more drop than `RECONNECT_WAITS` has waits: ends the run unless each long-lived connection restarts them.
#[tokio::test]
async fn a_connection_that_stays_up_restarts_the_reconnect_waits() {
    const DROPS: usize = 6;
    let (listener, mut arm) = listen().await;
    arm.reconnect.steady = Duration::from_millis(20);
    let server = tokio::spawn(async move {
        for drop in 0..DROPS {
            let mut ws = accept(&listener).await;
            handshake(&mut ws).await;
            if drop == 0 {
                say(&mut ws, handle_update("h1")).await;
            } else {
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
            ws.close(None).await.unwrap();
        }
        let mut last = accept(&listener).await;
        handshake(&mut last).await;
        hear_close(&mut last).await;
    });

    let (tx, mut rx, run) = start(arm);
    for _ in 0..DROPS {
        assert_eq!(recv_output(&mut rx).await, Output::Reconnecting);
        assert_eq!(recv_output(&mut rx).await, Output::Reconnected);
    }
    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    finish(server).await;
}

#[tokio::test]
async fn microphone_sent_while_a_resume_waits_reaches_the_resumed_session() {
    // More chunks than the 16-chunk `hears` channel holds: the resume's wait must keep reading it.
    const CHUNKS: usize = 24;
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        say(&mut first, handle_update("h1")).await;
        first.close(None).await.unwrap();

        let mut second = accept(&listener).await;
        handshake(&mut second).await;
        for _ in 0..CHUNKS {
            hear_audio(&mut second).await;
        }
        hear_close(&mut second).await;
    });

    let (tx, mut rx, run) = start(arm);
    assert_eq!(recv_output(&mut rx).await, Output::Reconnecting);
    for _ in 0..CHUNKS {
        tokio::time::timeout(HANG, tx.send(Input::Audio(pcm())))
            .await
            .expect("the resume reads the microphone")
            .unwrap();
    }
    assert_eq!(recv_output(&mut rx).await, Output::Reconnected);
    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    finish(server).await;
}

fn handle_update(handle: &str) -> Value {
    json!({ "sessionResumptionUpdate": { "newHandle": handle, "resumable": true } })
}

#[tokio::test]
async fn a_go_away_whose_reopen_fails_retries_on_the_handle_and_the_session_continues() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        say(&mut first, handle_update("h1")).await;
        say(&mut first, json!({ "goAway": { "timeLeft": "10s" } })).await;
        // The first reopen is cut before `setupComplete`.
        let mut refused = accept(&listener).await;
        assert_eq!(
            hear(&mut refused).await["setup"]["sessionResumption"],
            json!({ "handle": "h1" })
        );
        refused.close(None).await.unwrap();
        let mut third = accept(&listener).await;
        assert_eq!(
            handshake(&mut third).await["sessionResumption"],
            json!({ "handle": "h1" })
        );
        hear_audio(&mut third).await;
        say(&mut third, audio(&[7])).await;
        say(&mut third, turn_complete()).await;
        hear_close(&mut third).await;
    });

    let (tx, mut rx, run) = start(arm);
    assert_eq!(recv_output(&mut rx).await, Output::Reconnecting);
    assert_eq!(recv_output(&mut rx).await, Output::Reconnected);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![7]));
    assert_eq!(recv_output(&mut rx).await, Output::Done);

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    server.await.unwrap();
}

#[tokio::test]
async fn a_close_mid_turn_resumes_on_the_handle_and_keeps_waiting_audio_in_order() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        assert_eq!(handshake(&mut first).await["sessionResumption"], json!({}));
        say(&mut first, handle_update("h1")).await;
        hear_audio(&mut first).await;
        say(&mut first, audio(&[1])).await;
        first.close(None).await.unwrap();

        let mut second = accept(&listener).await;
        let setup = handshake(&mut second).await;
        assert_eq!(setup["sessionResumption"], json!({ "handle": "h1" }));
        assert_eq!(
            setup["systemInstruction"]["parts"][0]["text"],
            "Speak briefly and call dispatch tools."
        );
        // What waited in `hears` during the reconnect arrives first, in order.
        for byte in [0x21u8, 0x22] {
            assert_eq!(
                hear(&mut second).await,
                json!({ "realtimeInput": { "audio": {
                    "data": STANDARD.encode([byte]), "mimeType": "audio/pcm;rate=16000"
                } } })
            );
        }
        say(&mut second, audio(&[2])).await;
        say(&mut second, turn_complete()).await;
        hear_close(&mut second).await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![1]));
    assert_eq!(recv_output(&mut rx).await, Output::Reconnecting);
    for byte in [0x21u8, 0x22] {
        tx.send(Input::Audio(vec![byte])).await.unwrap();
    }
    assert_eq!(recv_output(&mut rx).await, Output::Done);
    assert_eq!(recv_output(&mut rx).await, Output::Reconnected);
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![2]));
    assert_eq!(recv_output(&mut rx).await, Output::Done);

    drop(tx);
    run.await.unwrap().expect("run returns Ok(())");
    server.await.unwrap();
}

#[tokio::test]
async fn a_close_with_no_handle_ends_the_session_as_before() {
    let (listener, arm) = listen().await;
    let (ended_tx, ended_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let mut first = accept(&listener).await;
        handshake(&mut first).await;
        hear_audio(&mut first).await;
        say(&mut first, audio(&[1])).await;
        first.close(None).await.unwrap();
        no_connection_until(&listener, ended_rx, "a second connection was made").await;
    });

    let (tx, mut rx, run) = start(arm);
    speak(&tx).await;
    assert_eq!(recv_output(&mut rx).await, SPOKEN);
    assert_eq!(recv_output(&mut rx).await, Output::Audio(vec![1]));
    assert!(matches!(run.await.unwrap(), Err(Failed::Unreached(_))));
    ended_tx.send(()).unwrap();
    assert!(rx.recv().await.is_none());
    server.await.unwrap();
}

#[tokio::test]
async fn a_close_naming_a_word_or_a_refusal_is_not_retried_even_with_a_handle() {
    for (code, reason, word) in [
        (
            CloseCode::Invalid,
            "API key not valid. Please pass a valid API key.",
            true,
        ),
        (
            CloseCode::Policy,
            "Request contains an invalid argument.",
            false,
        ),
    ] {
        let (listener, arm) = listen().await;
        let (ended_tx, ended_rx) = oneshot::channel();
        let server = tokio::spawn(async move {
            let mut ws = accept(&listener).await;
            handshake(&mut ws).await;
            say(&mut ws, handle_update("h1")).await;
            hear_audio(&mut ws).await;
            ws.close(Some(CloseFrame {
                code,
                reason: reason.into(),
            }))
            .await
            .unwrap();
            no_connection_until(&listener, ended_rx, "a retry would connect again").await;
        });
        let (tx, mut rx, run) = start(arm);
        speak(&tx).await;
        match run.await.unwrap() {
            Err(Failed::Word(w)) if word => assert_eq!(w, "invalid_key"),
            Err(Failed::Refused(_)) if !word => {}
            other => panic!("expected a refusal, got {other:?}"),
        }
        ended_tx.send(()).unwrap();
        assert!(rx.recv().await.is_none(), "no Reconnecting for a refusal");
        server.await.unwrap();
    }
}

#[tokio::test]
async fn a_close_naming_an_invalid_key_ends_run_with_invalid_key_and_hides_the_key() {
    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        hear(&mut ws).await;
        ws.close(Some(CloseFrame {
            code: CloseCode::Invalid,
            reason: "API key not valid. Please pass a valid API key.".into(),
        }))
        .await
        .unwrap();
    });
    let (_tx, rx) = mpsc::channel(1);
    let (says, _says_rx) = mpsc::channel(1);
    let err = arm
        .run(secret(), setup(), rx, says)
        .await
        .expect_err("a refused key ends run");
    assert!(
        matches!(&err, Failed::Word(w) if w == "invalid_key"),
        "{err:?}"
    );
    server.await.unwrap();

    let (listener, arm) = listen().await;
    let server = tokio::spawn(async move {
        let mut ws = accept(&listener).await;
        hear(&mut ws).await;
        ws.close(Some(CloseFrame {
            code: CloseCode::Policy,
            reason: format!("Request for key {TEST_KEY} contains an invalid argument.").into(),
        }))
        .await
        .unwrap();
    });
    let (_tx, rx) = mpsc::channel(1);
    let (says, _says_rx) = mpsc::channel(1);
    match arm.run(secret(), setup(), rx, says).await {
        Err(Failed::Refused(why)) => assert!(!why.contains(TEST_KEY), "{why}"),
        other => panic!("expected Refused, got {other:?}"),
    }
    server.await.unwrap();
}

#[tokio::test]
async fn link_reads_the_models_and_maps_an_invalid_key_and_no_credit() {
    let ok = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1beta/models"))
        .and(header("x-goog-api-key", TEST_KEY))
        .and(query_param("pageSize", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "models": [] })))
        .expect(1)
        .mount(&ok)
        .await;
    let arm = |server: &MockServer| Gemini {
        live: String::new(),
        models: format!("{}/v1beta/models", server.uri()),
        ..Gemini::default()
    };
    arm(&ok).link(&secret()).await.expect("200 links");

    let invalid = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1beta/models"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({ "error": {
            "code": 400,
            "message": "API key not valid. Please pass a valid API key.",
            "status": "INVALID_ARGUMENT",
            "details": [{
                "@type": "type.googleapis.com/google.rpc.ErrorInfo",
                "reason": "API_KEY_INVALID",
                "domain": "googleapis.com"
            }]
        } })))
        .mount(&invalid)
        .await;
    match arm(&invalid).link(&secret()).await {
        Err(Failed::Word(word)) => assert_eq!(word, "invalid_key"),
        other => panic!("expected invalid_key, got {other:?}"),
    }

    let broke = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1beta/models"))
        .respond_with(ResponseTemplate::new(402).set_body_json(json!({ "error": {
            "code": 402,
            "message": "Your Prepay credit balance is depleted.",
            "status": "RESOURCE_EXHAUSTED"
        } })))
        .mount(&broke)
        .await;
    match arm(&broke).link(&secret()).await {
        Err(Failed::Word(word)) => assert_eq!(word, "no_credit"),
        other => panic!("expected no_credit, got {other:?}"),
    }

    let denied = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v1beta/models"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({ "error": {
            "code": 403,
            "message": format!("Key {TEST_KEY} is blocked."),
            "status": "PERMISSION_DENIED"
        } })))
        .mount(&denied)
        .await;
    match arm(&denied).link(&secret()).await {
        Err(Failed::Refused(why)) => assert!(!why.contains(TEST_KEY), "{why}"),
        other => panic!("expected Refused, got {other:?}"),
    }

    assert!(matches!(
        arm(&ok).link(&Secret::new()).await,
        Err(Failed::Refused(_))
    ));
    assert!(matches!(
        Gemini {
            live: String::new(),
            models: "http://127.0.0.1:1/v1beta/models".into(),
            ..Gemini::default()
        }
        .link(&secret())
        .await,
        Err(Failed::Unreached(_))
    ));
}
