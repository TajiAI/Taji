//! OpenAI Realtime voice arm (`taji_plugin::voice::Voice`): the open microphone,
//! turns found by OpenAI's `semantic_vad` and every response created by the arm, over
//! one kernel-held WebSocket to `gpt-realtime-2.1-mini` at 24 kHz PCM16 mono
//! both ways, declaring `Tool::ALL` and no other tool. Swaps its session inside
//! OpenAI's 60-minute cap and reconnects a dropped one, reseeding the fresh session
//! with the call so far. Never logs a key, audio or a transcript.

#![forbid(unsafe_code)]

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use taji_plugin::voice::{
    Failed, Format, Input, Output, Preset, Reconnect, Secret, Setup, Tool, Turns, Voice,
    queue_during,
};
use taji_plugin::{Build, Manifest, Plugin, async_trait};
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

/// The one OpenAI Realtime model this arm speaks to.
pub const MODEL: &str = "gpt-realtime-2.1-mini";
const INPUT_TRANSCRIPTION_MODEL: &str = "gpt-4o-mini-transcribe";
const RATE_HZ: u32 = 24_000;
/// The reseed's size: the last 12 lines, 2,000 characters at most.
const LINES: usize = 12;
const LINES_CHARS: usize = 2_000;
const PCM_BYTES_PER_MS: usize = 2 * RATE_HZ as usize / 1000;
/// 10 s of 16-bit mono at `RATE_HZ`.
const REPLAY_BYTES: usize = 10_000 * PCM_BYTES_PER_MS;
/// `speech_started`'s `audio_start_ms` "includes the `prefix_padding_ms`", 300 ms by default.
const PREROLL_BYTES: usize = 500 * PCM_BYTES_PER_MS;

const RECOMMENDED: Option<&str> = Some("Recommended by OpenAI");

/// OpenAI's built-in realtime voices, its two recommended first; it publishes no descriptors.
const VOICES: [Preset; 10] = [
    Preset {
        id: "marin",
        name: "Marin",
        tone: RECOMMENDED,
    },
    Preset {
        id: "cedar",
        name: "Cedar",
        tone: RECOMMENDED,
    },
    Preset {
        id: "alloy",
        name: "Alloy",
        tone: None,
    },
    Preset {
        id: "ash",
        name: "Ash",
        tone: None,
    },
    Preset {
        id: "ballad",
        name: "Ballad",
        tone: None,
    },
    Preset {
        id: "coral",
        name: "Coral",
        tone: None,
    },
    Preset {
        id: "echo",
        name: "Echo",
        tone: None,
    },
    Preset {
        id: "sage",
        name: "Sage",
        tone: None,
    },
    Preset {
        id: "shimmer",
        name: "Shimmer",
        tone: None,
    },
    Preset {
        id: "verse",
        name: "Verse",
        tone: None,
    },
];

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Ends `ws` as RFC 6455 does: its Close, then the server's, read past whatever the server still had in flight.
/// Dropped with frames unread, Windows resets the connection and the server may never read the Close.
async fn hang_up(ws: &mut Ws, close_wait: Duration) {
    if ws.close(None).await.is_ok() {
        let _ = tokio::time::timeout(close_wait, async {
            while let Some(Ok(_)) = ws.next().await {}
        })
        .await;
    }
}

/// The OpenAI Realtime arm; `Default` points at OpenAI's realtime WebSocket for [`MODEL`]
/// and swaps sessions inside OpenAI's 60-minute cap.
pub struct OpenAi {
    pub url: String,
    /// From `session.created`, the session is swapped at the first moment no turn runs and no one speaks.
    pub swap_after: Duration,
    /// From `session.created`, the session is swapped whatever runs.
    pub swap_by: Duration,
    /// The waits between reconnect attempts.
    pub reconnect: Reconnect,
    /// The longest a hang-up waits for the server's Close.
    pub close_wait: Duration,
}

impl Default for OpenAi {
    fn default() -> Self {
        Self {
            url: format!("wss://api.openai.com/v1/realtime?model={MODEL}"),
            swap_after: Duration::from_secs(55 * 60),
            swap_by: Duration::from_secs(59 * 60),
            reconnect: Reconnect::default(),
            close_wait: Duration::from_secs(1),
        }
    }
}

impl OpenAi {
    /// Derives the REST models endpoint from `self.url` so tests pass one URL for both `link` and `run`.
    fn models_url(&self) -> String {
        let base = self.url.split('?').next().unwrap_or(&self.url);
        let http = if let Some(rest) = base.strip_prefix("wss://") {
            format!("https://{rest}")
        } else if let Some(rest) = base.strip_prefix("ws://") {
            format!("http://{rest}")
        } else {
            base.to_string()
        };
        let trimmed = http.trim_end_matches('/');
        if let Some(prefix) = trimmed.strip_suffix("/realtime") {
            format!("{prefix}/models")
        } else {
            format!("{trimmed}/v1/models")
        }
    }
}

impl Plugin for OpenAi {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.voice(Self::default());
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

fn key(secret: &Secret) -> Result<&str, Failed> {
    secret
        .get("key")
        .map(String::as_str)
        .filter(|k| !k.is_empty())
        .ok_or_else(|| Failed::Refused("OpenAI needs an API key.".into()))
}

fn sanitize(msg: &str, api_key: &str) -> String {
    if !api_key.is_empty() && msg.contains(api_key) {
        msg.replace(api_key, "[redacted]")
    } else {
        msg.to_string()
    }
}

/// OpenAI's error-codes guide: a billing stop is one of these codes, and its type "can still be `insufficient_quota`".
fn is_no_credit(code: Option<&str>, kind: Option<&str>) -> bool {
    const CODES: &[&str] = &[
        "credit_balance_exhausted",
        "organization_spend_limit_exceeded",
        "project_spend_limit_exceeded",
        "api_key_spend_limit_exceeded",
        "organization_usage_limit_exceeded",
    ];
    code.is_some_and(|c| CODES.contains(&c)) || kind == Some("insufficient_quota")
}

fn session_update_frame(setup: &Setup) -> Value {
    let tools: Vec<Value> = Tool::ALL
        .into_iter()
        .map(|t| {
            json!({
                "type": "function",
                "name": t.name(),
                "description": t.description(),
                "parameters": t.parameters(),
            })
        })
        .collect();
    json!({
        "type": "session.update",
        "session": {
            "type": "realtime",
            "output_modalities": ["audio"],
            "instructions": setup.instructions,
            "audio": {
                "input": {
                    "format": { "type": "audio/pcm", "rate": RATE_HZ },
                    "transcription": { "model": INPUT_TRANSCRIPTION_MODEL },
                    // Filtered before the VAD: fewer turns begun by room noise on a laptop's microphone.
                    "noise_reduction": { "type": "far_field" },
                    // The arm creates every response, so a server-made one never races a `Tell`'s.
                    "turn_detection": {
                        "type": "semantic_vad",
                        "create_response": false,
                        "interrupt_response": false,
                    },
                },
                "output": {
                    "format": { "type": "audio/pcm", "rate": RATE_HZ },
                    "voice": setup.voice,
                },
            },
            "tools": tools,
            "tool_choice": "auto",
        }
    })
}

struct Turn {
    /// Begun by a `Tell` handed to the provider; rule 2 holds until its `Done`.
    told: bool,
    /// The committed user item this turn answers.
    input: Option<String>,
    phase: Phase,
}

enum Phase {
    /// `response.create` sent; awaiting `response.created` and `response.done`.
    AwaitingResponse {
        response_id: Option<String>,
        cut: bool,
    },
    /// `response.done` emitted `Call`s; awaiting their `Input::Result`s.
    WaitingResults { pending: HashSet<String> },
    /// Completed or cut while ahead turns remain; emits `Output::Done` once at the front.
    Done,
}

/// Microphone chunks, the oldest dropped past a cap.
#[derive(Default, Clone)]
struct Clip {
    chunks: VecDeque<Vec<u8>>,
    bytes: usize,
}

impl Clip {
    fn push(&mut self, pcm: &[u8], cap: usize) {
        self.bytes += pcm.len();
        self.chunks.push_back(pcm.to_vec());
        while self.bytes > cap {
            let Some(old) = self.chunks.pop_front() else {
                break;
            };
            self.bytes -= old.len();
        }
    }
}

#[derive(Default)]
struct State {
    turns: Turns<Turn>,
    /// Between `speech_started` and `committed`: a `Tell` waits.
    speaking: bool,
    transcribed_items: HashSet<String>,
    /// This session's calls still owed a `Result`; one owed to an earlier session is dropped.
    calls: HashSet<String>,
    /// The call so far as `user: …` (with its item), `you: …`, `Taji: …`, which reseeds a fresh session.
    lines: VecDeque<(Option<String>, String)>,
    /// The live response's transcript, a `you:` line once it ends.
    spoke: String,
    /// The microphone's last 500 ms, always.
    preroll: Clip,
    /// The pre-roll and the speech from the last `speech_started` to its commit, kept until the
    /// `response.done` answering it: a fresh session hears it first.
    replay: Clip,
    /// The user item `replay` becomes.
    replay_item: Option<String>,
    /// The audio item of the latest response and the bytes of it relayed.
    audio: Option<(String, usize)>,
    /// What the last `Interrupted` cut: the page's `Played` truncates it, once.
    cut_audio: Option<(String, usize)>,
}

enum Flow {
    Continue,
    Closed,
}

impl State {
    fn note(&mut self, item: Option<&str>, line: String) {
        if self.lines.len() == LINES {
            self.lines.pop_front();
        }
        self.lines.push_back((item.map(str::to_string), line));
    }

    fn end_spoke(&mut self) {
        if !self.spoke.is_empty() {
            let spoke = std::mem::take(&mut self.spoke);
            self.note(None, format!("you: {spoke}"));
        }
    }

    /// The reseed's text: the last lines, cut from the front to `LINES_CHARS`.
    fn earlier(&self) -> Option<String> {
        if self.lines.is_empty() {
            return None;
        }
        let joined = self
            .lines
            .iter()
            .map(|(_, line)| line.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let start = joined
            .char_indices()
            .rev()
            .nth(LINES_CHARS - 1)
            .map_or(0, |(i, _)| i);
        Some(format!("Earlier in this call:\n{}", &joined[start..]))
    }

    fn forget_replay(&mut self) {
        self.replay = Clip::default();
        self.replay_item = None;
    }

    /// The live response's transcript becomes a line, then rule 8's opening.
    async fn reconnecting(&mut self, says: &mpsc::Sender<Output>) -> Flow {
        self.end_spoke();
        match self.turns.reconnecting(says).await {
            Ok(()) => Flow::Continue,
            Err(_) => Flow::Closed,
        }
    }

    /// Forgets what only the old session knew. The replay is kept, and its user line goes,
    /// so the fresh session does not hear the request twice.
    fn new_session(&mut self) {
        if let Some(item) = self.replay_item.take()
            && !self.replay.chunks.is_empty()
        {
            self.lines
                .retain(|(i, _)| i.as_deref() != Some(item.as_str()));
        }
        self.speaking = false;
        self.calls.clear();
        self.transcribed_items.clear();
        self.audio = None;
        self.cut_audio = None;
    }

    /// Emits the front turns' `Done`s, then begins the oldest waiting `Tell` once no
    /// turn runs and the user is not speaking.
    async fn flush(&mut self, ws: &mut Ws, says: &mpsc::Sender<Output>) -> Result<Flow, Failed> {
        let flushed = self
            .turns
            .flush(
                |t| matches!(t.phase, Phase::Done),
                |running| running.is_empty() && !self.speaking,
                says,
            )
            .await;
        let Ok(next) = flushed else {
            return Ok(Flow::Closed);
        };
        let Some(text) = next else {
            return Ok(Flow::Continue);
        };
        let item = json!({
            "type": "conversation.item.create",
            "item": {
                "type": "message",
                "role": "user",
                "content": [{ "type": "input_text", "text": text }],
            },
        });
        self.note(None, format!("Taji: {text}"));
        self.respond(ws, true, None, Some(item)).await?;
        Ok(Flow::Continue)
    }

    /// Queues the turn before sending, so a drop mid-send still gives its `Done`.
    async fn respond(
        &mut self,
        ws: &mut Ws,
        told: bool,
        input: Option<String>,
        item: Option<Value>,
    ) -> Result<(), Failed> {
        self.turns.running.push_back(Turn {
            told,
            input,
            phase: Phase::AwaitingResponse {
                response_id: None,
                cut: false,
            },
        });
        if let Some(item) = item {
            send_json(ws, &item).await?;
        }
        send_json(ws, &json!({ "type": "response.create" })).await
    }

    /// Cuts every running turn: its response cancelled, a late `Result` resuming nothing.
    async fn cut(&mut self, ws: &mut Ws) -> Result<(), Failed> {
        for turn in &mut self.turns.running {
            match &mut turn.phase {
                Phase::AwaitingResponse {
                    response_id,
                    cut: cut @ false,
                } => {
                    *cut = true;
                    let frame = match response_id {
                        Some(id) => json!({ "type": "response.cancel", "response_id": id }),
                        None => json!({ "type": "response.cancel" }),
                    };
                    send_json(ws, &frame).await?;
                }
                Phase::WaitingResults { .. } => turn.phase = Phase::Done,
                _ => {}
            }
        }
        Ok(())
    }

    async fn on_input(
        &mut self,
        input: Input,
        ws: &mut Ws,
        says: &mpsc::Sender<Output>,
    ) -> Result<Flow, Failed> {
        match input {
            Input::Audio(pcm) => {
                if !pcm.is_empty() {
                    self.preroll.push(&pcm, PREROLL_BYTES);
                    if self.speaking {
                        self.replay.push(&pcm, REPLAY_BYTES);
                    }
                    send_json(
                        ws,
                        &json!({
                            "type": "input_audio_buffer.append",
                            "audio": STANDARD.encode(&pcm),
                        }),
                    )
                    .await?;
                }
                Ok(Flow::Continue)
            }
            Input::Cut => {
                self.cut(ws).await?;
                self.flush(ws, says).await
            }
            Input::Result { call, output } => {
                if !self.calls.remove(&call) {
                    return Ok(Flow::Continue);
                }
                send_json(
                    ws,
                    &json!({
                        "type": "conversation.item.create",
                        "item": {
                            "type": "function_call_output",
                            "call_id": call,
                            "output": output,
                        },
                    }),
                )
                .await?;
                let mut resume = false;
                for turn in &mut self.turns.running {
                    if let Phase::WaitingResults { pending } = &mut turn.phase
                        && pending.remove(&call)
                    {
                        if pending.is_empty() {
                            turn.phase = Phase::AwaitingResponse {
                                response_id: None,
                                cut: false,
                            };
                            resume = true;
                        }
                        break;
                    }
                }
                if resume {
                    send_json(ws, &json!({ "type": "response.create" })).await?;
                }
                Ok(Flow::Continue)
            }
            Input::Tell(text) => {
                self.turns.tell(text);
                self.flush(ws, says).await
            }
            Input::Played { ms } => {
                // A truncate deletes the item's transcript, so audio heard to its end keeps it.
                if let Some((item_id, bytes)) = self.cut_audio.take()
                    && (ms as usize) < bytes / PCM_BYTES_PER_MS
                {
                    send_json(
                        ws,
                        &json!({
                            "type": "conversation.item.truncate",
                            "item_id": item_id,
                            "content_index": 0,
                            "audio_end_ms": ms,
                        }),
                    )
                    .await?;
                }
                Ok(Flow::Continue)
            }
        }
    }

    fn is_live_response(&self, resp_id: &str) -> bool {
        self.turns.running.iter().any(|turn| {
            matches!(
                &turn.phase,
                Phase::AwaitingResponse {
                    response_id: Some(id),
                    cut: false,
                } if id == resp_id
            )
        })
    }

    async fn on_event(
        &mut self,
        frame: &Value,
        api_key: &str,
        ws: &mut Ws,
        says: &mpsc::Sender<Output>,
    ) -> Result<Flow, Failed> {
        match frame["type"].as_str().unwrap_or("") {
            "error" => classify_ws_error(&frame["error"], api_key).map(|()| Flow::Continue),
            "input_audio_buffer.speech_started" => {
                self.speaking = true;
                self.replay = self.preroll.clone();
                self.replay_item = frame["item_id"].as_str().map(str::to_string);
                self.cut(ws).await?;
                self.cut_audio = self.audio.take();
                // Sent even with no turn running: the client may still be playing a finished one.
                if says.send(Output::Interrupted).await.is_err() {
                    return Ok(Flow::Closed);
                }
                self.flush(ws, says).await
            }
            "input_audio_buffer.committed" => {
                self.speaking = false;
                let told = self.turns.running.iter().any(|t| t.told);
                if says.send(Output::Began { spoken: !told }).await.is_err() {
                    return Ok(Flow::Closed);
                }
                let input = frame["item_id"].as_str().map(str::to_string);
                self.respond(ws, false, input, None).await?;
                Ok(Flow::Continue)
            }
            "conversation.item.input_audio_transcription.delta" => {
                let item_id = frame["item_id"].as_str().unwrap_or("");
                if let Some(delta) = frame["delta"].as_str().filter(|s| !s.is_empty()) {
                    if !item_id.is_empty() {
                        self.transcribed_items.insert(item_id.to_string());
                    }
                    if says.send(Output::Heard(delta.to_string())).await.is_err() {
                        return Ok(Flow::Closed);
                    }
                }
                Ok(Flow::Continue)
            }
            "conversation.item.input_audio_transcription.completed" => {
                let item_id = frame["item_id"].as_str().unwrap_or("");
                let had_deltas = !item_id.is_empty() && self.transcribed_items.remove(item_id);
                let Some(transcript) = frame["transcript"].as_str().filter(|s| !s.is_empty())
                else {
                    return Ok(Flow::Continue);
                };
                self.note(Some(item_id), format!("user: {transcript}"));
                if !had_deltas
                    && says
                        .send(Output::Heard(transcript.to_string()))
                        .await
                        .is_err()
                {
                    return Ok(Flow::Closed);
                }
                Ok(Flow::Continue)
            }
            "response.created" => {
                if let Some(id) = frame["response"]["id"].as_str() {
                    for turn in &mut self.turns.running {
                        if let Phase::AwaitingResponse {
                            response_id: slot @ None,
                            ..
                        } = &mut turn.phase
                        {
                            *slot = Some(id.to_string());
                            break;
                        }
                    }
                }
                Ok(Flow::Continue)
            }
            "response.output_audio.delta" => {
                let Some(resp_id) = frame["response_id"].as_str() else {
                    return Ok(Flow::Continue);
                };
                if !self.is_live_response(resp_id) {
                    return Ok(Flow::Continue);
                }
                if let Some(b64) = frame["delta"].as_str()
                    && let Ok(bytes) = STANDARD.decode(b64)
                    && !bytes.is_empty()
                {
                    if let Some(item_id) = frame["item_id"].as_str() {
                        match &mut self.audio {
                            Some((id, received)) if id == item_id => *received += bytes.len(),
                            slot => *slot = Some((item_id.to_string(), bytes.len())),
                        }
                    }
                    if says.send(Output::Audio(bytes)).await.is_err() {
                        return Ok(Flow::Closed);
                    }
                }
                Ok(Flow::Continue)
            }
            "response.output_audio_transcript.delta" => {
                let Some(resp_id) = frame["response_id"].as_str() else {
                    return Ok(Flow::Continue);
                };
                if !self.is_live_response(resp_id) {
                    return Ok(Flow::Continue);
                }
                if let Some(delta) = frame["delta"].as_str().filter(|s| !s.is_empty()) {
                    self.spoke.push_str(delta);
                    if says.send(Output::Spoke(delta.to_string())).await.is_err() {
                        return Ok(Flow::Closed);
                    }
                }
                Ok(Flow::Continue)
            }
            "response.done" => {
                let resp = &frame["response"];
                let resp_id = resp["id"].as_str();
                let status = resp["status"].as_str().unwrap_or("");
                if status == "failed" {
                    let err = &resp["status_details"]["error"];
                    let code = err["code"].as_str();
                    let kind = err["type"].as_str();
                    if is_no_credit(code, kind) {
                        return Err(Failed::Word("no_credit".into()));
                    }
                    if code == Some("invalid_api_key") || kind == Some("authentication_error") {
                        return Err(Failed::Word("invalid_key".into()));
                    }
                }
                let Some(idx) = resp_id.and_then(|id| {
                    self.turns.running.iter().position(|t| {
                        matches!(
                            &t.phase,
                            Phase::AwaitingResponse {
                                response_id: Some(rid),
                                ..
                            } if rid == id
                        )
                    })
                }) else {
                    return Ok(Flow::Continue);
                };
                if self.replay_item.is_some() && self.turns.running[idx].input == self.replay_item {
                    self.forget_replay();
                }
                self.end_spoke();
                let cut = matches!(
                    self.turns.running[idx].phase,
                    Phase::AwaitingResponse { cut: true, .. }
                );
                if cut || status != "completed" {
                    self.turns.running[idx].phase = Phase::Done;
                    return self.flush(ws, says).await;
                }
                let mut known = Vec::new();
                let mut unknown = Vec::new();
                for item in resp["output"].as_array().into_iter().flatten() {
                    if item["type"].as_str() != Some("function_call") {
                        continue;
                    }
                    let Some(call_id) = item["call_id"].as_str() else {
                        continue;
                    };
                    let name = item["name"].as_str().unwrap_or("");
                    if let Some(tool) = Tool::named(name) {
                        let arguments = item["arguments"]
                            .as_str()
                            .and_then(|s| serde_json::from_str::<Value>(s).ok())
                            .unwrap_or_else(|| json!({}));
                        known.push((call_id.to_string(), tool, arguments));
                    } else {
                        unknown.push(call_id.to_string());
                    }
                }
                for call_id in &unknown {
                    send_json(
                        ws,
                        &json!({
                            "type": "conversation.item.create",
                            "item": {
                                "type": "function_call_output",
                                "call_id": call_id,
                                "output": json!({ "error": "Unknown tool." }).to_string(),
                            },
                        }),
                    )
                    .await?;
                }
                if !known.is_empty() {
                    let pending: HashSet<String> =
                        known.iter().map(|(id, _, _)| id.clone()).collect();
                    self.calls.extend(pending.iter().cloned());
                    self.turns.running[idx].phase = Phase::WaitingResults { pending };
                    for (id, tool, arguments) in known {
                        if says
                            .send(Output::Call {
                                id,
                                tool,
                                arguments,
                            })
                            .await
                            .is_err()
                        {
                            return Ok(Flow::Closed);
                        }
                    }
                    return Ok(Flow::Continue);
                }
                // Re-asking after a call to an unknown tool can loop; the error output stays in context for the next turn.
                self.turns.running[idx].phase = Phase::Done;
                self.flush(ws, says).await
            }
            _ => Ok(Flow::Continue),
        }
    }
}

fn classify_ws_error(err: &Value, api_key: &str) -> Result<(), Failed> {
    let code = err["code"].as_str();
    let kind = err["type"].as_str();
    if code == Some("response_cancel_not_active") {
        return Ok(());
    }
    if code == Some("invalid_api_key") || kind == Some("authentication_error") {
        return Err(Failed::Word("invalid_key".into()));
    }
    if is_no_credit(code, kind) {
        return Err(Failed::Word("no_credit".into()));
    }
    let msg = sanitize(err["message"].as_str().unwrap_or("error"), api_key);
    let why = format!("OpenAI Realtime: {msg}");
    if matches!(kind, Some("invalid_request_error" | "permission_error")) {
        Err(Failed::Refused(why))
    } else {
        Err(Failed::Unreached(why))
    }
}

fn classify_connect_error(err: tungstenite::Error, api_key: &str) -> Failed {
    if let tungstenite::Error::Http(resp) = err {
        let status = resp.status().as_u16();
        if status == 401 {
            return Failed::Word("invalid_key".into());
        }
        let body: Value = resp
            .body()
            .as_deref()
            .and_then(|b| serde_json::from_slice(b).ok())
            .unwrap_or(Value::Null);
        let code = body["error"]["code"].as_str();
        let kind = body["error"]["type"].as_str();
        if is_no_credit(code, kind) {
            return Failed::Word("no_credit".into());
        }
        let msg = sanitize(
            body["error"]["message"]
                .as_str()
                .unwrap_or("connection rejected"),
            api_key,
        );
        let why = format!("OpenAI Realtime answered {status}: {msg}");
        return if (400..500).contains(&status) && status != 429 {
            Failed::Refused(why)
        } else {
            Failed::Unreached(why)
        };
    }
    Failed::Unreached(format!(
        "OpenAI Realtime: {}",
        sanitize(&err.to_string(), api_key)
    ))
}

async fn send_json(ws: &mut Ws, frame: &Value) -> Result<(), Failed> {
    ws.send(Message::text(frame.to_string()))
        .await
        .map_err(|_| Failed::Unreached("OpenAI Realtime socket closed.".into()))
}

enum WsEvent {
    Frame(Value),
    Closed(String),
}

async fn next_ws_event(ws: &mut Ws) -> WsEvent {
    loop {
        match ws.next().await {
            Some(Ok(Message::Text(text))) => {
                if let Ok(frame) = serde_json::from_str::<Value>(text.as_str()) {
                    return WsEvent::Frame(frame);
                }
            }
            Some(Ok(Message::Close(Some(frame)))) => {
                let code = u16::from(frame.code);
                return WsEvent::Closed(format!("OpenAI Realtime closed ({code})."));
            }
            Some(Ok(Message::Close(None))) | None => {
                return WsEvent::Closed("OpenAI Realtime socket closed.".into());
            }
            Some(Ok(_)) => {}
            Some(Err(_)) => {
                return WsEvent::Closed("OpenAI Realtime socket ended.".into());
            }
        }
    }
}

async fn expect(ws: &mut Ws, expected: &str, api_key: &str) -> Result<(), Failed> {
    loop {
        match next_ws_event(ws).await {
            WsEvent::Frame(frame) => match frame["type"].as_str().unwrap_or("") {
                "error" => classify_ws_error(&frame["error"], api_key)?,
                kind if kind == expected => return Ok(()),
                _ => {}
            },
            WsEvent::Closed(why) => return Err(Failed::Unreached(why)),
        }
    }
}

enum End {
    /// `hears` or `says` closed.
    Over,
    /// The session is due for a swap.
    Swap,
}

impl OpenAi {
    /// Opens and sets up a session, reseeds it with the call so far and replays the
    /// speech not yet committed; `None` once `hears` closes.
    async fn open(
        &self,
        api_key: &str,
        setup: &Setup,
        state: &State,
        hears: &mut mpsc::Receiver<Input>,
        waiting: &mut VecDeque<Input>,
    ) -> Result<Option<(Ws, Instant)>, Failed> {
        let mut req = self
            .url
            .as_str()
            .into_client_request()
            .map_err(|_| Failed::Unreached("OpenAI Realtime URL is invalid.".into()))?;
        let auth = HeaderValue::from_str(&format!("Bearer {api_key}"))
            .map_err(|_| Failed::Word("invalid_key".into()))?;
        req.headers_mut().insert(AUTHORIZATION, auth);

        let Some(connected) = queue_during(connect_async(req), hears, waiting).await else {
            return Ok(None);
        };
        let (mut ws, _) = connected.map_err(|e| classify_connect_error(e, api_key))?;
        let Some(created) =
            queue_during(expect(&mut ws, "session.created", api_key), hears, waiting).await
        else {
            hang_up(&mut ws, self.close_wait).await;
            return Ok(None);
        };
        created?;
        let created = Instant::now();
        send_json(&mut ws, &session_update_frame(setup)).await?;
        let Some(updated) =
            queue_during(expect(&mut ws, "session.updated", api_key), hears, waiting).await
        else {
            hang_up(&mut ws, self.close_wait).await;
            return Ok(None);
        };
        updated?;

        // One system item: OpenAI's reference gives an assistant item two different content types.
        if let Some(text) = state.earlier() {
            send_json(
                &mut ws,
                &json!({
                    "type": "conversation.item.create",
                    "item": {
                        "type": "message",
                        "role": "system",
                        "content": [{ "type": "input_text", "text": text }],
                    },
                }),
            )
            .await?;
        }
        for pcm in &state.replay.chunks {
            send_json(
                &mut ws,
                &json!({ "type": "input_audio_buffer.append", "audio": STANDARD.encode(pcm) }),
            )
            .await?;
        }
        Ok(Some((ws, created)))
    }

    /// Serves one session until it is over, due for a swap, or fails.
    #[allow(clippy::too_many_arguments)]
    async fn serve(
        &self,
        ws: &mut Ws,
        created: Instant,
        state: &mut State,
        hears: &mut mpsc::Receiver<Input>,
        waiting: &mut VecDeque<Input>,
        says: &mpsc::Sender<Output>,
        api_key: &str,
    ) -> Result<End, Failed> {
        while let Some(input) = waiting.pop_front() {
            if matches!(state.on_input(input, ws, says).await?, Flow::Closed) {
                return Ok(End::Over);
            }
        }
        // A Tell held through a reopen, which cleared `speaking`, begins here.
        if matches!(state.flush(ws, says).await?, Flow::Closed) {
            return Ok(End::Over);
        }
        loop {
            let idle = state.turns.running.is_empty() && !state.speaking;
            let due = created + if idle { self.swap_after } else { self.swap_by };
            let flow = tokio::select! {
                biased;
                maybe = hears.recv() => match maybe {
                    Some(input) => state.on_input(input, ws, says).await?,
                    None => Flow::Closed,
                },
                ev = next_ws_event(ws) => match ev {
                    WsEvent::Frame(frame) => state.on_event(&frame, api_key, ws, says).await?,
                    WsEvent::Closed(why) => return Err(Failed::Unreached(why)),
                },
                () = tokio::time::sleep_until(due) => return Ok(End::Swap),
            };
            if matches!(flow, Flow::Closed) {
                return Ok(End::Over);
            }
        }
    }
}

#[async_trait]
impl Voice for OpenAi {
    fn id(&self) -> &'static str {
        "openai"
    }

    fn name(&self) -> &'static str {
        "OpenAI"
    }

    fn fields(&self) -> &'static [&'static str] {
        &["key"]
    }

    fn format(&self) -> Format {
        Format {
            input_hz: RATE_HZ,
            output_hz: RATE_HZ,
        }
    }

    fn voices(&self) -> &'static [Preset] {
        &VOICES
    }

    async fn link(&self, secret: &Secret) -> Result<(), Failed> {
        let api_key = key(secret)?;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .map_err(|_| Failed::Unreached("OpenAI HTTP client unavailable.".into()))?;
        let resp = http
            .get(self.models_url())
            .bearer_auth(api_key)
            .send()
            .await
            .map_err(|e| Failed::Unreached(format!("OpenAI: {}", e.without_url())))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        if status.as_u16() == 401 {
            return Err(Failed::Word("invalid_key".into()));
        }
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        let code = body["error"]["code"].as_str();
        let kind = body["error"]["type"].as_str();
        if is_no_credit(code, kind) {
            return Err(Failed::Word("no_credit".into()));
        }
        let msg = sanitize(
            body["error"]["message"]
                .as_str()
                .unwrap_or("no reason given"),
            api_key,
        );
        let why = format!("OpenAI answered {status}: {msg}");
        if status.is_client_error() && status.as_u16() != 429 {
            Err(Failed::Refused(why))
        } else {
            Err(Failed::Unreached(why))
        }
    }

    async fn run(
        &self,
        secret: Secret,
        setup: Setup,
        mut hears: mpsc::Receiver<Input>,
        says: mpsc::Sender<Output>,
    ) -> Result<(), Failed> {
        let api_key = key(&secret)?.to_string();
        let mut state = State::default();
        let mut waiting = VecDeque::new();
        let mut reconnect = self.reconnect;
        let Some((mut ws, mut created)) = self
            .open(&api_key, &setup, &state, &mut hears, &mut waiting)
            .await?
        else {
            return Ok(());
        };
        loop {
            let served = self
                .serve(
                    &mut ws,
                    created,
                    &mut state,
                    &mut hears,
                    &mut waiting,
                    &says,
                    &api_key,
                )
                .await;
            let dropped = match served {
                Ok(End::Over) => {
                    hang_up(&mut ws, self.close_wait).await;
                    return Ok(());
                }
                Ok(End::Swap) => None,
                Err(e @ Failed::Unreached(_)) => Some(e),
                Err(e) => return Err(e),
            };
            // A planned swap with no turn running opens the new session before closing the old, unseen (rule 8).
            let mut cut = dropped.is_some() || !state.turns.running.is_empty();
            if cut && matches!(state.reconnecting(&says).await, Flow::Closed) {
                return Ok(());
            }
            state.new_session();
            reconnect.ended(created);
            // A drop or a failed attempt waits before the next; a planned swap opens at once.
            let mut failed = dropped;
            let opened = loop {
                if let Some(failed) = failed.take() {
                    let Some(wait) = reconnect.next() else {
                        return Err(failed);
                    };
                    if queue_during(tokio::time::sleep(wait), &mut hears, &mut waiting)
                        .await
                        .is_none()
                    {
                        return Ok(());
                    }
                }
                match self
                    .open(&api_key, &setup, &state, &mut hears, &mut waiting)
                    .await
                {
                    Ok(opened) => break opened,
                    Err(e @ Failed::Unreached(_)) => failed = Some(e),
                    Err(e) => return Err(e),
                }
                if !cut {
                    cut = true;
                    if matches!(state.reconnecting(&says).await, Flow::Closed) {
                        return Ok(());
                    }
                }
            };
            let Some((new_ws, new_created)) = opened else {
                hang_up(&mut ws, self.close_wait).await;
                return Ok(());
            };
            // The old session hangs up beside the new one, which serves from now.
            let mut old = std::mem::replace(&mut ws, new_ws);
            let close_wait = self.close_wait;
            tokio::spawn(async move { hang_up(&mut old, close_wait).await });
            created = new_created;
            if cut && says.send(Output::Reconnected).await.is_err() {
                hang_up(&mut ws, self.close_wait).await;
                return Ok(());
            }
        }
    }
}
