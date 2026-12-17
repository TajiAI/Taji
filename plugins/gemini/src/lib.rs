//! Gemini Live voice arm (`taji_plugin::voice::Voice`): the open microphone
//! under Google's automatic activity detection, over one kernel-held
//! `BidiGenerateContent` WebSocket to `gemini-4-live`, 16 kHz PCM16 mono in
//! and 24 kHz out, declaring `Tool::ALL` and no other tool. The server's
//! `interrupted` is the user's barge-in; its first output with no turn live
//! begins a spoken turn. A `goAway` swaps at the first moment no turn runs and
//! no input transcription arrived for `quiet`, or when 5 s of its `timeLeft`
//! remain; a close while a resumption handle is held reconnects after
//! `RECONNECT_WAITS`, the microphone queued meanwhile; both
//! resume inside `run` on the newest handle, and a swap that ends a running
//! turn is told as `Reconnecting`, its `Done`s, `Reconnected`. Never logs a
//! key, audio or a transcript.

#![forbid(unsafe_code)]

use std::collections::{HashMap, VecDeque};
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
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

/// The one Gemini Live model this arm speaks to.
pub const MODEL: &str = "gemini-4-live";
const INPUT_HZ: u32 = 16_000;
const OUTPUT_HZ: u32 = 24_000;
const INPUT_MIME: &str = "audio/pcm;rate=16000";

/// Google's prebuilt voices, each with its own one-word descriptor.
const VOICES: [Preset; 9] = [
    Preset {
        id: "Kore",
        name: "Kore",
        tone: Some("Firm"),
    },
    Preset {
        id: "Charon",
        name: "Charon",
        tone: Some("Informative"),
    },
    Preset {
        id: "Sulafat",
        name: "Sulafat",
        tone: Some("Warm"),
    },
    Preset {
        id: "Iapetus",
        name: "Iapetus",
        tone: Some("Clear"),
    },
    Preset {
        id: "Erinome",
        name: "Erinome",
        tone: Some("Clear"),
    },
    Preset {
        id: "Schedar",
        name: "Schedar",
        tone: Some("Even"),
    },
    Preset {
        id: "Vindemiatrix",
        name: "Vindemiatrix",
        tone: Some("Gentle"),
    },
    Preset {
        id: "Achird",
        name: "Achird",
        tone: Some("Friendly"),
    },
    Preset {
        id: "Puck",
        name: "Puck",
        tone: Some("Upbeat"),
    },
];

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// The Gemini Live arm; `Default` points at Google's endpoints.
pub struct Gemini {
    /// The `BidiGenerateContent` WebSocket, without its `?key=`.
    pub live: String,
    /// The REST models list `link` reads.
    pub models: String,
    /// A `goAway` waits for this long without an `inputTranscription` before it swaps.
    pub quiet: Duration,
    /// The waits between reconnect attempts.
    pub reconnect: Reconnect,
}

impl Default for Gemini {
    fn default() -> Self {
        Self {
            live: "wss://generativelanguage.googleapis.com/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent".into(),
            models: "https://generativelanguage.googleapis.com/v1beta/models".into(),
            quiet: Duration::from_secs(1),
            reconnect: Reconnect::default(),
        }
    }
}

impl Plugin for Gemini {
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
        .ok_or_else(|| Failed::Refused("Gemini needs an API key.".into()))
}

fn sanitize(msg: &str, api_key: &str) -> String {
    if api_key.is_empty() {
        msg.to_string()
    } else {
        msg.replace(api_key, "[redacted]")
    }
}

/// Google's error words: `API_KEY_INVALID` is an invalid key's `ErrorInfo.reason`
/// (and its message "API key not valid"); 402 is a depleted prepay balance.
fn refusal(status: Option<u16>, text: &str, api_key: &str, what: &str) -> Failed {
    if status == Some(401) || text.contains("API_KEY_INVALID") || text.contains("API key not valid")
    {
        return Failed::Word("invalid_key".into());
    }
    if status == Some(402) || text.contains("credit balance is depleted") {
        return Failed::Word("no_credit".into());
    }
    let why = format!("{what}: {}", sanitize(text, api_key));
    match status {
        Some(s) if (400..500).contains(&s) && s != 429 => Failed::Refused(why),
        _ => Failed::Unreached(why),
    }
}

fn setup_frame(setup: &Setup, handle: Option<&str>) -> Value {
    let declarations: Vec<Value> = Tool::ALL
        .into_iter()
        .map(|t| {
            json!({
                "name": t.name(),
                "description": t.description(),
                "parametersJsonSchema": t.parameters(),
                // 4 Live defaults to `NON_BLOCKING`, which speaks on before a
                // result; turn rule 5 holds a turn's output until its `Result`.
                // Google refuses `BLOCKING` once thinking is above `MINIMAL`, so
                // `generationConfig` names no `thinkingConfig`.
                "behavior": "BLOCKING",
            })
        })
        .collect();
    let resumption = match handle {
        Some(h) => json!({ "handle": h }),
        None => json!({}),
    };
    let mut transcription = json!({});
    if !setup.vocabulary.is_empty() {
        transcription["customVocabulary"] = json!(setup.vocabulary);
    }
    json!({
        "setup": {
            "model": format!("models/{MODEL}"),
            // The reference's `generationConfig`; the WebSocket guide's top-level
            // `responseModalities` is refused with 1007 "Cannot find field".
            "generationConfig": {
                "responseModalities": ["AUDIO"],
                "speechConfig": {
                    "voiceConfig": { "prebuiltVoiceConfig": { "voiceName": setup.voice } },
                },
            },
            "systemInstruction": { "parts": [{ "text": setup.instructions }] },
            "tools": [{ "functionDeclarations": declarations }],
            // No `realtimeInputConfig`: automatic activity detection and
            // `START_OF_ACTIVITY_INTERRUPTS` are the defaults.
            "inputAudioTranscription": transcription,
            "outputAudioTranscription": {},
            "sessionResumption": resumption,
            "contextWindowCompression": { "slidingWindow": {} },
        }
    })
}

/// A function response's `response` is an object: the kernel's `{"error": …}`
/// stays as it is, any other output is `{"result": …}`.
fn response_of(output: &str) -> Value {
    match serde_json::from_str::<Value>(output) {
        Ok(v @ Value::Object(_)) => v,
        _ => json!({ "result": output }),
    }
}

#[derive(Default)]
struct Turn {
    /// A `Tell` began it, or it began while a told turn awaited its `Done` (rule 2).
    told: bool,
    /// `Input::Cut` or the server's `interrupted` cut it: its output is dropped.
    cut: bool,
    /// Its generation ended (`turnComplete`, or the connection that ran it went away).
    over: bool,
    /// Calls emitted without their `Result`, id to name.
    pending: HashMap<String, String>,
    /// Function responses held until the whole `toolCall` is answered.
    answered: Vec<Value>,
}

#[derive(Default)]
struct State {
    turns: Turns<Turn>,
    handle: Option<String>,
    /// A `goAway` the old socket is still serving.
    go_away: Option<GoAway>,
    /// When the last non-empty `inputTranscription` arrived.
    last_input: Option<Instant>,
}

struct GoAway {
    /// When 5 s of `timeLeft` remain; none when the frame names no time.
    swap_by: Option<Instant>,
}

/// What `timeLeft` keeps in hand for the swap itself.
const SWAP_MARGIN: Duration = Duration::from_secs(5);

/// A protobuf `Duration` in JSON is seconds, with a fraction, ending in `s`: `"10s"`, `"3.5s"`.
fn parse_duration(text: &str) -> Option<Duration> {
    let secs = text.strip_suffix('s')?.parse::<f64>().ok()?;
    Duration::try_from_secs_f64(secs).ok()
}

enum Flow {
    Continue,
    Reconnect,
    Closed,
}

/// False once the session has stopped listening.
async fn emit(says: &mpsc::Sender<Output>, out: Output) -> bool {
    says.send(out).await.is_ok()
}

impl State {
    /// The turn the server's next event belongs to: the oldest still generating.
    fn live(&mut self) -> Option<&mut Turn> {
        self.turns.running.iter_mut().find(|t| !t.over)
    }

    /// Each ended turn at the front leaves with its `Done`; then, with no turn
    /// live, the oldest waiting `Tell` begins its own.
    async fn flush(&mut self, ws: &mut Ws, says: &mpsc::Sender<Output>) -> Result<Flow, Failed> {
        let flushed = self
            .turns
            .flush(
                |t| t.over && (t.cut || t.pending.is_empty()),
                |running| running.iter().all(|t| t.over),
                says,
            )
            .await;
        let Ok(next) = flushed else {
            return Ok(Flow::Closed);
        };
        if let Some(text) = next {
            send_json(
                ws,
                &json!({
                    "clientContent": {
                        "turns": [{ "role": "user", "parts": [{ "text": text }] }],
                        "turnComplete": true,
                    }
                }),
            )
            .await?;
            self.turns.running.push_back(Turn {
                told: true,
                ..Turn::default()
            });
        }
        Ok(Flow::Continue)
    }

    /// The server's output begins a turn unless one is live.
    async fn begin(&mut self, says: &mpsc::Sender<Output>) -> Flow {
        if self.live().is_some() {
            return Flow::Continue;
        }
        let told = self.turns.running.iter().any(|t| t.told);
        self.turns.running.push_back(Turn {
            told,
            ..Turn::default()
        });
        if emit(says, Output::Began { spoken: !told }).await {
            Flow::Continue
        } else {
            Flow::Closed
        }
    }

    /// Cuts every turn, as the session cuts every owner and drops their queued
    /// calls: a cut turn waits on no `Result`, and a late one finds no call and
    /// sends nothing. `answer` tells the server its waiting calls were
    /// interrupted, so its turn reaches `turnComplete`; at an interruption of
    /// its own the server discards them itself.
    async fn cut(
        &mut self,
        answer: bool,
        ws: &mut Ws,
        says: &mpsc::Sender<Output>,
    ) -> Result<Flow, Failed> {
        for turn in &mut self.turns.running {
            turn.cut = true;
            let mut responses = std::mem::take(&mut turn.answered);
            responses.extend(
                turn.pending
                    .drain()
                    .map(|(id, name)| interrupted(&json!(id), &json!(name))),
            );
            if answer && !turn.over && !responses.is_empty() {
                send_tool_response(ws, responses).await?;
            }
        }
        self.flush(ws, says).await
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
                    send_json(
                        ws,
                        &json!({
                            "realtimeInput": {
                                "audio": { "data": STANDARD.encode(&pcm), "mimeType": INPUT_MIME }
                            }
                        }),
                    )
                    .await?;
                }
                Ok(Flow::Continue)
            }
            Input::Cut => self.cut(true, ws, says).await,
            Input::Result { call, output } => {
                let Some(turn) = self
                    .turns
                    .running
                    .iter_mut()
                    .find(|t| t.pending.contains_key(&call))
                else {
                    return Ok(Flow::Continue);
                };
                let name = turn.pending.remove(&call).unwrap_or_default();
                turn.answered.push(json!({
                    "id": call,
                    "name": name,
                    "response": response_of(&output),
                }));
                if turn.pending.is_empty() {
                    let responses = std::mem::take(&mut turn.answered);
                    if !turn.over {
                        send_tool_response(ws, responses).await?;
                    }
                }
                self.flush(ws, says).await
            }
            Input::Tell(text) => {
                self.turns.tell(text);
                self.flush(ws, says).await
            }
            // Gemini has no truncate.
            Input::Played { .. } => Ok(Flow::Continue),
        }
    }

    async fn on_event(
        &mut self,
        frame: &Value,
        ws: &mut Ws,
        says: &mpsc::Sender<Output>,
    ) -> Result<Flow, Failed> {
        if let Some(update) = frame.get("sessionResumptionUpdate") {
            if update["resumable"].as_bool() == Some(true)
                && let Some(h) = update["newHandle"].as_str().filter(|h| !h.is_empty())
            {
                self.handle = Some(h.to_string());
            }
            return Ok(Flow::Continue);
        }
        if let Some(away) = frame.get("goAway") {
            let left = away["timeLeft"].as_str().and_then(parse_duration);
            self.go_away = Some(GoAway {
                swap_by: left.map(|left| Instant::now() + left.saturating_sub(SWAP_MARGIN)),
            });
            return Ok(Flow::Continue);
        }
        if let Some(call) = frame.get("toolCall") {
            return self.on_tool_call(call, ws, says).await;
        }
        if let Some(cancel) = frame.get("toolCallCancellation") {
            let ids: Vec<&str> = cancel["ids"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            for turn in &mut self.turns.running {
                turn.pending.retain(|id, _| !ids.contains(&id.as_str()));
                turn.answered
                    .retain(|r| !r["id"].as_str().is_some_and(|id| ids.contains(&id)));
            }
            return self.flush(ws, says).await;
        }
        if let Some(content) = frame.get("serverContent") {
            return self.on_content(content, ws, says).await;
        }
        Ok(Flow::Continue)
    }

    async fn on_tool_call(
        &mut self,
        call: &Value,
        ws: &mut Ws,
        says: &mpsc::Sender<Output>,
    ) -> Result<Flow, Failed> {
        let calls: Vec<&Value> = call["functionCalls"]
            .as_array()
            .into_iter()
            .flatten()
            .collect();
        if calls.is_empty() {
            return Ok(Flow::Continue);
        }
        if let Flow::Closed = self.begin(says).await {
            return Ok(Flow::Closed);
        }
        let Some(turn) = self.live() else {
            return Ok(Flow::Continue);
        };
        if turn.cut {
            // The server's turn waits on these; answering lets it reach its `turnComplete`.
            let responses = calls
                .iter()
                .map(|c| interrupted(&c["id"], &c["name"]))
                .collect();
            send_tool_response(ws, responses).await?;
            return Ok(Flow::Continue);
        }
        let mut emitted = Vec::new();
        for c in calls {
            let (Some(id), Some(name)) = (c["id"].as_str(), c["name"].as_str()) else {
                continue;
            };
            match Tool::named(name) {
                Some(tool) => {
                    turn.pending.insert(id.to_string(), name.to_string());
                    emitted.push(Output::Call {
                        id: id.to_string(),
                        tool,
                        arguments: c.get("args").cloned().unwrap_or_else(|| json!({})),
                    });
                }
                None => turn.answered.push(json!({
                    "id": id,
                    "name": name,
                    "response": { "error": "Unknown tool." },
                })),
            }
        }
        if turn.pending.is_empty() && !turn.answered.is_empty() {
            let responses = std::mem::take(&mut turn.answered);
            send_tool_response(ws, responses).await?;
        }
        for out in emitted {
            if !emit(says, out).await {
                return Ok(Flow::Closed);
            }
        }
        Ok(Flow::Continue)
    }

    async fn on_content(
        &mut self,
        content: &Value,
        ws: &mut Ws,
        says: &mpsc::Sender<Output>,
    ) -> Result<Flow, Failed> {
        if let Some(text) = content["inputTranscription"]["text"]
            .as_str()
            .filter(|s| !s.is_empty())
        {
            self.last_input = Some(Instant::now());
            if !emit(says, Output::Heard(text.to_string())).await {
                return Ok(Flow::Closed);
            }
        }
        if content["interrupted"].as_bool() == Some(true) {
            if !emit(says, Output::Interrupted).await {
                return Ok(Flow::Closed);
            }
            if let Flow::Closed = self.cut(false, ws, says).await? {
                return Ok(Flow::Closed);
            }
        }
        let parts = content["modelTurn"]["parts"].as_array();
        let spoke = content["outputTranscription"]["text"]
            .as_str()
            .filter(|s| !s.is_empty());
        if (parts.is_some_and(|p| !p.is_empty()) || spoke.is_some())
            && let Flow::Closed = self.begin(says).await
        {
            return Ok(Flow::Closed);
        }
        let mut outs = Vec::new();
        if let Some(turn) = self.live() {
            if !turn.cut {
                for part in parts.into_iter().flatten() {
                    if let Some(bytes) = part["inlineData"]["data"]
                        .as_str()
                        .and_then(|b64| STANDARD.decode(b64).ok())
                        .filter(|b| !b.is_empty())
                    {
                        outs.push(Output::Audio(bytes));
                    }
                }
                outs.extend(spoke.map(|text| Output::Spoke(text.to_string())));
            }
            // A `turnComplete` while a call waits on its result is held: the
            // tool response starts the generation whose own `turnComplete` ends the turn.
            if content["turnComplete"].as_bool() == Some(true)
                && (turn.cut || turn.pending.is_empty())
            {
                turn.over = true;
            }
        }
        for out in outs {
            if !emit(says, out).await {
                return Ok(Flow::Closed);
            }
        }
        self.flush(ws, says).await
    }

    /// A pending `goAway` swaps once its time is down to `SWAP_MARGIN`, or once
    /// no turn runs and no input transcription arrived for `quiet`.
    fn swap_due(&self, quiet: Duration) -> bool {
        let Some(away) = &self.go_away else {
            return false;
        };
        let now = Instant::now();
        away.swap_by.is_some_and(|t| now >= t)
            || (self.turns.running.is_empty() && self.last_input.is_none_or(|t| now >= t + quiet))
    }

    /// The next moment `swap_due` can turn true on time alone.
    fn swap_wake(&self, quiet: Duration) -> Option<Instant> {
        let away = self.go_away.as_ref()?;
        let quiet_ends = self
            .last_input
            .filter(|_| self.turns.running.is_empty())
            .map(|t| t + quiet);
        [away.swap_by, quiet_ends].into_iter().flatten().min()
    }

    /// Hands the reopened session what `hears` gave while it opened, in order, then flushes.
    async fn reopened(
        &mut self,
        waiting: &mut VecDeque<Input>,
        ws: &mut Ws,
        says: &mpsc::Sender<Output>,
    ) -> Result<Flow, Failed> {
        while let Some(input) = waiting.pop_front() {
            if matches!(self.on_input(input, ws, says).await?, Flow::Closed) {
                return Ok(Flow::Closed);
            }
        }
        self.flush(ws, says).await
    }
}

fn interrupted(id: &Value, name: &Value) -> Value {
    json!({ "id": id, "name": name, "response": { "error": "The user interrupted." } })
}

async fn send_tool_response(ws: &mut Ws, responses: Vec<Value>) -> Result<(), Failed> {
    send_json(
        ws,
        &json!({ "toolResponse": { "functionResponses": responses } }),
    )
    .await
}

async fn send_json(ws: &mut Ws, frame: &Value) -> Result<(), Failed> {
    ws.send(Message::text(frame.to_string()))
        .await
        .map_err(|_| Failed::Unreached("Gemini Live socket closed.".into()))
}

enum WsEvent {
    Frame(Value),
    Closed(Failed),
}

/// Google sends each server message as JSON, in a text or a binary frame.
async fn next_ws_event(ws: &mut Ws, api_key: &str) -> WsEvent {
    loop {
        let bytes = match ws.next().await {
            Some(Ok(Message::Text(text))) => text.as_bytes().to_vec(),
            Some(Ok(Message::Binary(bin))) => bin.to_vec(),
            Some(Ok(Message::Close(Some(frame)))) => {
                let code = u16::from(frame.code);
                let reason = format!("closed ({code}) {}", frame.reason.as_str());
                let status = matches!(code, 1007 | 1008).then_some(400);
                return WsEvent::Closed(refusal(status, &reason, api_key, "Gemini Live"));
            }
            Some(Ok(Message::Close(None))) | None => {
                return WsEvent::Closed(Failed::Unreached("Gemini Live socket closed.".into()));
            }
            Some(Ok(_)) => continue,
            Some(Err(_)) => {
                return WsEvent::Closed(Failed::Unreached("Gemini Live socket ended.".into()));
            }
        };
        if let Ok(frame) = serde_json::from_slice::<Value>(&bytes) {
            return WsEvent::Frame(frame);
        }
    }
}

impl Gemini {
    /// Reopens on the held handle, each attempt after the next of `reconnect`'s
    /// waits, while what `hears` hands waits in `waiting`; `None` once `hears`
    /// closes. A key or credit failure or a refusal ends it at once, spent waits
    /// with the last error.
    #[allow(clippy::too_many_arguments)]
    async fn resume(
        &self,
        api_key: &str,
        setup: &Setup,
        handle: Option<&str>,
        mut last: Failed,
        reconnect: &mut Reconnect,
        hears: &mut mpsc::Receiver<Input>,
        waiting: &mut VecDeque<Input>,
    ) -> Result<Option<Ws>, Failed> {
        loop {
            let Some(wait) = reconnect.next() else {
                return Err(last);
            };
            let attempt = async {
                tokio::time::sleep(wait).await;
                self.open(api_key, setup, handle).await
            };
            match queue_during(attempt, hears, waiting).await {
                None => return Ok(None),
                Some(Ok(ws)) => return Ok(Some(ws)),
                Some(Err(failed @ (Failed::Word(_) | Failed::Refused(_)))) => return Err(failed),
                Some(Err(failed)) => last = failed,
            }
        }
    }

    /// Connects, sends `setup` (resuming `handle` when one is held) and waits for `setupComplete`.
    async fn open(&self, api_key: &str, setup: &Setup, handle: Option<&str>) -> Result<Ws, Failed> {
        let url = format!("{}?key={api_key}", self.live);
        let (mut ws, _) = connect_async(url.as_str())
            .await
            .map_err(|e| connect_error(e, api_key))?;
        send_json(&mut ws, &setup_frame(setup, handle)).await?;
        loop {
            match next_ws_event(&mut ws, api_key).await {
                WsEvent::Frame(frame) if frame.get("setupComplete").is_some() => return Ok(ws),
                WsEvent::Frame(_) => {}
                WsEvent::Closed(failed) => return Err(failed),
            }
        }
    }
}

fn connect_error(err: tungstenite::Error, api_key: &str) -> Failed {
    if let tungstenite::Error::Http(resp) = err {
        let status = resp.status().as_u16();
        let body = resp
            .body()
            .as_deref()
            .map(String::from_utf8_lossy)
            .unwrap_or_default()
            .into_owned();
        return refusal(Some(status), &body, api_key, "Gemini Live");
    }
    Failed::Unreached(format!(
        "Gemini Live: {}",
        sanitize(&err.to_string(), api_key)
    ))
}

#[async_trait]
impl Voice for Gemini {
    fn id(&self) -> &'static str {
        "gemini"
    }

    fn name(&self) -> &'static str {
        "Gemini"
    }

    fn fields(&self) -> &'static [&'static str] {
        &["key"]
    }

    fn format(&self) -> Format {
        Format {
            input_hz: INPUT_HZ,
            output_hz: OUTPUT_HZ,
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
            .map_err(|_| Failed::Unreached("Gemini HTTP client unavailable.".into()))?;
        let resp = http
            .get(&self.models)
            .header("x-goog-api-key", api_key)
            .query(&[("pageSize", "1")])
            .send()
            .await
            .map_err(|e| Failed::Unreached(format!("Gemini: {}", e.without_url())))?;
        let status = resp.status();
        if status.is_success() {
            return Ok(());
        }
        let body = resp.text().await.unwrap_or_default();
        Err(refusal(
            Some(status.as_u16()),
            &body,
            api_key,
            &format!("Gemini answered {status}"),
        ))
    }

    async fn run(
        &self,
        secret: Secret,
        setup: Setup,
        mut hears: mpsc::Receiver<Input>,
        says: mpsc::Sender<Output>,
    ) -> Result<(), Failed> {
        let api_key = key(&secret)?.to_string();
        let mut ws = self.open(&api_key, &setup, None).await?;
        let mut state = State::default();
        let mut up_since = Instant::now();
        let mut reconnect = self.reconnect;
        let mut waiting = VecDeque::new();
        loop {
            let wake = state.swap_wake(self.quiet);
            let flow = tokio::select! {
                biased;
                maybe = hears.recv() => match maybe {
                    Some(input) => state.on_input(input, &mut ws, &says).await,
                    None => Ok(Flow::Closed),
                },
                ev = next_ws_event(&mut ws, &api_key) => match ev {
                    WsEvent::Frame(frame) => state.on_event(&frame, &mut ws, &says).await,
                    WsEvent::Closed(failed) => Err(failed),
                },
                () = async {
                    match wake {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => Ok(Flow::Continue),
            };
            let flow = match flow {
                Ok(flow) => flow,
                // Only a lost connection with a handle to resume reconnects; a key
                // or credit failure, a refusal and a loss with no handle end the session.
                Err(failed @ Failed::Unreached(_)) if state.handle.is_some() => {
                    if state.turns.reconnecting(&says).await.is_err() {
                        return Ok(());
                    }
                    reconnect.ended(up_since);
                    let Some(next) = self
                        .resume(
                            &api_key,
                            &setup,
                            state.handle.as_deref(),
                            failed,
                            &mut reconnect,
                            &mut hears,
                            &mut waiting,
                        )
                        .await?
                    else {
                        return Ok(());
                    };
                    ws = next;
                    up_since = Instant::now();
                    state.go_away = None;
                    if !emit(&says, Output::Reconnected).await {
                        return Ok(());
                    }
                    state.reopened(&mut waiting, &mut ws, &says).await?
                }
                Err(failed) => return Err(failed),
            };
            let flow = match flow {
                Flow::Continue if state.swap_due(self.quiet) => Flow::Reconnect,
                flow => flow,
            };
            match flow {
                Flow::Continue => {}
                Flow::Closed => {
                    let _ = ws.close(None).await;
                    return Ok(());
                }
                Flow::Reconnect => {
                    state.go_away = None;
                    // A swap with no turn running, the new connection open before
                    // the old one closes, is unseen; a reopen that fails is not.
                    let mut seen = !state.turns.running.is_empty();
                    if seen && state.turns.reconnecting(&says).await.is_err() {
                        return Ok(());
                    }
                    let next = match self.open(&api_key, &setup, state.handle.as_deref()).await {
                        Ok(next) => next,
                        Err(failed @ Failed::Unreached(_)) => {
                            if !seen {
                                seen = true;
                                if state.turns.reconnecting(&says).await.is_err() {
                                    return Ok(());
                                }
                            }
                            reconnect.ended(up_since);
                            let Some(next) = self
                                .resume(
                                    &api_key,
                                    &setup,
                                    state.handle.as_deref(),
                                    failed,
                                    &mut reconnect,
                                    &mut hears,
                                    &mut waiting,
                                )
                                .await?
                            else {
                                let _ = ws.close(None).await;
                                return Ok(());
                            };
                            next
                        }
                        Err(failed) => return Err(failed),
                    };
                    up_since = Instant::now();
                    let _ = std::mem::replace(&mut ws, next).close(None).await;
                    if seen && !emit(&says, Output::Reconnected).await {
                        return Ok(());
                    }
                    if matches!(
                        state.reopened(&mut waiting, &mut ws, &says).await?,
                        Flow::Closed
                    ) {
                        let _ = ws.close(None).await;
                        return Ok(());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn away(last_input: Option<Instant>) -> State {
        State {
            go_away: Some(GoAway { swap_by: None }),
            last_input,
            ..State::default()
        }
    }

    /// The swap waits `quiet` after the last input, and a later input moves it out.
    #[test]
    fn a_later_input_moves_the_quiet_swap_out() {
        let quiet = Duration::from_secs(3600);
        let first = Instant::now();
        let later = first + Duration::from_secs(1);
        assert_eq!(away(Some(first)).swap_wake(quiet), Some(first + quiet));
        assert_eq!(away(Some(later)).swap_wake(quiet), Some(later + quiet));
        assert!(!away(Some(later)).swap_due(quiet));
        assert!(away(Some(first)).swap_due(Duration::ZERO));
        assert!(
            away(None).swap_due(quiet),
            "no input heard: nothing to wait for"
        );
    }
}
