//! The Gateway: IDENTIFY with intent DIRECT_MESSAGES, heartbeat, RESUME on a
//! dropped socket ([doc](https://docs.discord.com/developers/events/gateway)).
//! Discord resets the token at 1,000 Identify calls a day, so [`Gate`] paces them.

use crate::Discord;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::sync::MutexGuard;
use std::time::{Duration, UNIX_EPOCH};
use taji_plugin::channel::{Inbound, Inbox};
use taji_plugin::report::Failed;
use tokio::net::TcpStream;
use tokio::time::{Instant, interval_at, sleep_until};
use tokio_tungstenite::tungstenite::{Message, protocol::CloseFrame};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

const DIRECT_MESSAGES: u64 = 1 << 12;
const DISCORD_EPOCH_MS: u64 = 1_420_070_400_000;
/// Discord allows `max_concurrency` Identify calls per 5 s; Taji runs one shard, so one.
const IDENTIFY_BACKOFF: Duration = Duration::from_secs(5);
const IDENTIFY_BACKOFF_MAX: Duration = Duration::from_secs(600);

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Session {
    id: String,
    url: String,
    seq: Option<u64>,
}

/// What outlives one `listen`, since the kernel reruns `run` after every `Unreached`: the session to resume, and
/// when the next Identify may go.
pub(crate) struct Gate {
    session: Option<Session>,
    identify_at: Option<Instant>,
    backoff: Duration,
}

impl Gate {
    /// A new link may carry another bot's token, which must never resume this one's session.
    pub(crate) fn forget_session(&mut self) {
        self.session = None;
    }
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            session: None,
            identify_at: None,
            backoff: IDENTIFY_BACKOFF,
        }
    }
}

impl Discord {
    /// Runs until a socket ends in a way this run cannot mend; a session still resumable waits in the gate for the
    /// kernel's next `run`.
    pub(crate) async fn listen(&self, token: &str, inbox: &Inbox) -> Failed {
        let mut session = self.gate().session.take();
        let failed = loop {
            let url = match &session {
                Some(s) => s.url.clone(),
                None => match self.identify_url(token).await {
                    Ok(url) => url,
                    Err(failed) => break failed,
                },
            };
            if let Err(failed) = self.connection(&url, token, inbox, &mut session).await {
                break failed;
            }
        };
        self.gate().session = session;
        failed
    }

    pub(crate) fn gate(&self) -> MutexGuard<'_, Gate> {
        crate::held(&self.gate)
    }

    /// The Gateway URL for a new session, once the gate allows an Identify: [`IDENTIFY_BACKOFF`] after the last,
    /// doubling to [`IDENTIFY_BACKOFF_MAX`] until a session is `READY`, and none while Discord's
    /// `session_start_limit.remaining` is 0.
    async fn identify_url(&self, token: &str) -> Result<String, Failed> {
        let at = self.gate().identify_at;
        if let Some(at) = at {
            sleep_until(at).await;
        }
        let bot = self
            .call(token, self.http.get(format!("{}/gateway/bot", self.api)))
            .await?;
        let limit = &bot["session_start_limit"];
        let mut gate = self.gate();
        if limit["remaining"].as_u64() == Some(0) {
            // As a 429 naming no seconds: no hold, and the kernel's rerun asks again, sending no Identify.
            let Some(wait) = limit["reset_after"].as_u64().map(Duration::from_millis) else {
                return Err(Failed::Unreached(
                    "Discord's daily session starts are spent and it named no reset; Taji asks again at its next run."
                        .into(),
                ));
            };
            gate.identify_at = Some(Instant::now() + wait);
            return Err(Failed::Unreached(format!(
                "Discord's daily session starts are spent; Taji connects again in {} min.",
                wait.as_secs().div_ceil(60)
            )));
        }
        let url = bot["url"]
            .as_str()
            .ok_or_else(|| Failed::Unreached("Discord gave no gateway.".into()))?;
        gate.identify_at = Some(Instant::now() + gate.backoff);
        gate.backoff = (gate.backoff * 2).min(IDENTIFY_BACKOFF_MAX);
        Ok(url.to_owned())
    }

    /// One socket. `Ok` means it ended after a dispatch with its session intact: connect again, resuming.
    async fn connection(
        &self,
        url: &str,
        token: &str,
        inbox: &Inbox,
        session: &mut Option<Session>,
    ) -> Result<(), Failed> {
        let (mut ws, _) =
            connect_async(format!("{}/?v=10&encoding=json", url.trim_end_matches('/')))
                .await
                .map_err(|e| Failed::Unreached(format!("Discord gateway: {e}")))?;
        let hello = match read(&mut ws).await {
            Ok(hello) => hello,
            Err(close) => return ended(close, false, session),
        };
        let Some(interval) = hello["d"]["heartbeat_interval"]
            .as_u64()
            .filter(|_| hello["op"] == 10)
        else {
            return Err(Failed::Unreached(
                "Discord gateway did not say hello.".into(),
            ));
        };
        let first = match session.as_ref() {
            Some(s) => {
                json!({ "op": 6, "d": { "token": token, "session_id": s.id, "seq": s.seq } })
            }
            None => json!({ "op": 2, "d": {
                "token": token,
                "intents": DIRECT_MESSAGES,
                "properties": { "os": std::env::consts::OS, "browser": "taji", "device": "taji" },
            } }),
        };
        transmit(&mut ws, first).await;

        let period = Duration::from_millis(interval);
        let mut beat = interval_at(Instant::now() + period.mul_f64(jitter()), period);
        let (mut acked, mut live) = (true, false);
        loop {
            tokio::select! {
                _ = beat.tick() => {
                    if !acked {
                        // Zombied: dropping the socket leaves the session resumable.
                        return ended(None, live, session);
                    }
                    acked = false;
                    heartbeat(&mut ws, session).await;
                }
                frame = read(&mut ws) => {
                    let frame = match frame {
                        Ok(frame) => frame,
                        Err(close) => return ended(close, live, session),
                    };
                    match frame["op"].as_u64() {
                        Some(0) => {
                            live = true;
                            self.dispatch(&frame, inbox, session);
                        }
                        Some(1) => heartbeat(&mut ws, session).await,
                        Some(7) => return ended(None, live, session),
                        Some(9) if frame["d"] == true => return ended(None, live, session),
                        Some(9) => {
                            *session = None;
                            return Err(Failed::Unreached("Discord invalidated the session.".into()));
                        }
                        Some(11) => acked = true,
                        _ => {}
                    }
                }
            }
        }
    }

    fn dispatch(&self, frame: &Value, inbox: &Inbox, session: &mut Option<Session>) {
        let seq = frame["s"].as_u64();
        let d = &frame["d"];
        match frame["t"].as_str() {
            Some("READY") => {
                if let (Some(id), Some(url)) =
                    (d["session_id"].as_str(), d["resume_gateway_url"].as_str())
                {
                    *session = Some(Session {
                        id: id.into(),
                        url: url.into(),
                        seq,
                    });
                    self.gate().backoff = IDENTIFY_BACKOFF;
                }
            }
            Some("MESSAGE_CREATE") => {
                if let Some(inbound) = direct_message(d) {
                    inbox.heard(inbound);
                }
            }
            Some("INTERACTION_CREATE") => {
                if let Some((inbound, callback)) = pressed(d) {
                    self.ack_interaction(&callback);
                    inbox.heard(inbound);
                }
            }
            _ => {}
        }
        if let (Some(s), Some(seq)) = (session.as_mut(), seq) {
            s.seq = Some(seq);
        }
    }

    /// Updates the message in place to strip its buttons (type 7) within Discord's 3 s window; logged, not retried.
    fn ack_interaction(&self, callback: &str) {
        let url = format!("{}{callback}", self.api);
        let http = self.http.clone();
        tokio::spawn(async move {
            let body = json!({ "type": 7, "data": { "components": [] } });
            match http.post(url).json(&body).send().await {
                Ok(resp) if resp.status().is_success() => {}
                Ok(resp) => {
                    eprintln!("discord: interaction callback returned {}", resp.status());
                }
                Err(e) => {
                    eprintln!("discord: interaction callback failed: {}", e.without_url());
                }
            }
        });
    }
}

/// A snowflake carries its creation time in ms past the Discord epoch.
fn snowflake_at_utc(id: &str) -> Option<i64> {
    let ms = (id.parse::<u64>().ok()? >> 22) + DISCORD_EPOCH_MS;
    Some((ms / 1000) as i64)
}

/// A user's DM to the bot: no `guild_id`, an author that is not a bot (so never the bot's own sends). The
/// Gateway is authenticated by the bot's token, so `author.id` is the platform's word. A system message has no text.
fn direct_message(d: &Value) -> Option<Inbound> {
    if !d["guild_id"].is_null() || d["author"]["bot"] == true {
        return None;
    }
    let (id, sender, text) = (
        d["id"].as_str()?,
        d["author"]["id"].as_str()?,
        d["content"].as_str()?,
    );
    if text.is_empty() {
        return None;
    }
    Some(Inbound {
        id: id.into(),
        sender: sender.into(),
        at_utc: snowflake_at_utc(id)?,
        text: text.into(),
    })
}

/// A user's button press in a DM (`type` 3 component interaction, `data.component_type` 2 button, no `guild_id`).
/// The Gateway is authenticated by the bot's token, so `user.id` is the platform's word.
fn pressed(d: &Value) -> Option<(Inbound, String)> {
    if !d["guild_id"].is_null()
        || d["type"].as_u64() != Some(3)
        || d["data"]["component_type"].as_u64() != Some(2)
    {
        return None;
    }
    let (id, sender, text, token) = (
        d["id"].as_str()?,
        d["user"]["id"].as_str()?,
        d["data"]["custom_id"].as_str().filter(|s| !s.is_empty())?,
        d["token"].as_str().filter(|s| !s.is_empty())?,
    );
    let at_utc = snowflake_at_utc(id)?;
    Some((
        Inbound {
            id: id.into(),
            sender: sender.into(),
            at_utc,
            text: text.into(),
        },
        format!("/interactions/{id}/{token}/callback"),
    ))
}

/// Why a socket ended: a code that retrying cannot mend, one that ends the session, or `Ok` to resume. Any other
/// end before the connection's first dispatch keeps `session` for the rerun to resume.
fn ended(
    close: Option<CloseFrame>,
    live: bool,
    session: &mut Option<Session>,
) -> Result<(), Failed> {
    if let Some(frame) = close {
        let code = u16::from(frame.code);
        let why = format!("Discord closed the gateway ({code}): {}", frame.reason);
        let failed = match code {
            4004 | 4010..=4014 => Some(Failed::Refused(why)),
            1000 | 1001 | 4007 | 4009 => Some(Failed::Unreached(why)),
            _ => None,
        };
        if let Some(failed) = failed {
            *session = None;
            return Err(failed);
        }
    }
    if live {
        Ok(())
    } else {
        Err(Failed::Unreached(
            "Discord gateway closed before a session began.".into(),
        ))
    }
}

/// The next JSON frame, or why there is none: a close frame, or `None` for a dropped socket.
async fn read(ws: &mut Ws) -> Result<Value, Option<CloseFrame>> {
    loop {
        match ws.next().await {
            Some(Ok(Message::Text(text))) => {
                if let Ok(frame) = serde_json::from_str(text.as_str()) {
                    return Ok(frame);
                }
            }
            Some(Ok(Message::Close(close))) => return Err(close),
            Some(Ok(_)) => {}
            Some(Err(_)) | None => return Err(None),
        }
    }
}

async fn heartbeat(ws: &mut Ws, session: &Option<Session>) {
    transmit(
        ws,
        json!({ "op": 1, "d": session.as_ref().and_then(|s| s.seq) }),
    )
    .await;
}

/// A broken socket surfaces on the next `read`, so a failed write needs no handling of its own.
async fn transmit(ws: &mut Ws, frame: Value) {
    let _ = ws.send(Message::text(frame.to_string())).await;
}

/// Discord spreads the first heartbeat over a random fraction of the interval.
fn jitter() -> f64 {
    let nanos = taji_plugin::clock::system_now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    f64::from(nanos) / 1e9
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};
    use tokio::net::TcpListener;
    use tokio::sync::Notify;
    use tokio_tungstenite::accept_async;
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
    use wiremock::matchers::{body_json, header, method, path};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    type Server = WebSocketStream<TcpStream>;

    async fn say(ws: &mut Server, frame: Value) {
        ws.send(Message::text(frame.to_string())).await.unwrap();
    }

    /// The next JSON frame, or `None` once the client has closed or reset the socket.
    async fn try_hear(ws: &mut Server) -> Option<Value> {
        loop {
            match ws.next().await? {
                Ok(Message::Text(t)) => return Some(serde_json::from_str(t.as_str()).unwrap()),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }

    async fn hear(ws: &mut Server) -> Value {
        try_hear(ws).await.expect("the client hung up")
    }

    /// Longer than any test runs, so the client never beats on its own and a late ack cannot zombie it.
    const QUIET: u64 = 60_000;

    /// A wait ends on an event; this only ends a hang.
    const HANG: Duration = Duration::from_secs(60);

    /// Holds tokio's clock still but for `advance`, so no timer races a socket's I/O: a running blocking task keeps a
    /// paused clock from jumping to the next timer. It runs until the sender drops, [`HANG`] at most.
    fn hold_clock() -> std::sync::mpsc::Sender<()> {
        let (holding, held) = std::sync::mpsc::channel();
        tokio::time::pause();
        tokio::task::spawn_blocking(move || held.recv_timeout(HANG));
        holding
    }

    /// `rerun` asks `api` nothing until `wait` is out on the held clock: of what it hears a millisecond before, the
    /// test's own two GETs, one after the other, are the last.
    async fn waits_out(
        wait: Duration,
        rerun: &mut (impl Future<Output = Failed> + Unpin),
        api: &MockServer,
        case: &str,
    ) {
        const MS: Duration = Duration::from_millis(1);
        let before = api.received_requests().await.unwrap().len();
        let marked = async {
            tokio::time::advance(wait - MS).await;
            for _ in 0..2 {
                reqwest::get(format!("{}/marker", api.uri())).await.unwrap();
            }
        };
        tokio::select! {
            failed = rerun => panic!("{case}: did not wait: {failed:?}"),
            () = marked => {}
        }
        let heard = api.received_requests().await.unwrap();
        assert_eq!(
            heard.len(),
            before + 2,
            "{case}: asked before {wait:?} were out"
        );
        // A timer lands on the millisecond after its deadline.
        tokio::time::advance(2 * MS).await;
    }

    async fn hello(ws: &mut Server, interval: u64) {
        say(
            ws,
            json!({ "op": 10, "d": { "heartbeat_interval": interval } }),
        )
        .await;
    }

    fn message(seq: u64, id: &str, d: Value) -> Value {
        let mut d = d;
        d["id"] = id.into();
        json!({ "op": 0, "s": seq, "t": "MESSAGE_CREATE", "d": d })
    }

    /// A snowflake made at 2025-12-29T00:50:32Z.
    const DM_ID: &str = "1455000000000000000";
    const DM_AT: i64 = 1_766_969_432;

    #[tokio::test]
    async fn identifies_hears_only_a_users_dm_and_resumes_after_a_drop() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = format!("ws://{}", listener.local_addr().unwrap());
        let api = MockServer::start().await;
        gateway_bot(&api, &gateway, 1000).await;

        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            hello(&mut ws, QUIET).await;
            let identify = hear(&mut ws).await;
            assert_eq!(identify["op"], 2);
            assert_eq!(identify["d"]["token"], "t0k");
            assert_eq!(identify["d"]["intents"], 4096);
            say(
                &mut ws,
                json!({ "op": 0, "s": 1, "t": "READY", "d": { "session_id": "sess", "resume_gateway_url": gateway } }),
            )
            .await;
            let dm = json!({ "channel_id": "9", "content": "buy 1", "author": { "id": "42" } });
            say(&mut ws, message(2, DM_ID, dm.clone())).await;
            say(
                &mut ws,
                message(
                    3,
                    "5",
                    json!({ "guild_id": "7", "content": "in a server", "author": { "id": "42" } }),
                ),
            )
            .await;
            say(
                &mut ws,
                message(
                    4,
                    "6",
                    json!({ "content": "the bot's own", "author": { "id": "1", "bot": true } }),
                ),
            )
            .await;
            say(
                &mut ws,
                message(5, "8", json!({ "content": "", "author": { "id": "42" } })),
            )
            .await;
            // A requested heartbeat (op 1) carries the last sequence the client saw.
            say(&mut ws, json!({ "op": 1 })).await;
            loop {
                let frame = hear(&mut ws).await;
                if frame["op"] == 1 && frame["d"] == 5 {
                    break;
                }
            }
            drop(ws);

            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            hello(&mut ws, QUIET).await;
            let resume = hear(&mut ws).await;
            assert_eq!(resume["op"], 6);
            assert_eq!(resume["d"]["session_id"], "sess");
            assert_eq!(resume["d"]["seq"], 5);
            assert_eq!(resume["d"]["token"], "t0k");
            say(&mut ws, json!({ "op": 0, "s": 6, "t": "RESUMED", "d": {} })).await;
            say(
                &mut ws,
                message(
                    7,
                    "10",
                    json!({ "content": "again", "author": { "id": "42" } }),
                ),
            )
            .await;
            ws.close(Some(CloseFrame {
                code: CloseCode::Library(4004),
                reason: "Authentication failed.".into(),
            }))
            .await
            .unwrap();
            let _ = ws.next().await;
        });

        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        let inbox = Inbox::new(move |m| sink.lock().unwrap().push(m));
        let failed = Discord::at(&api.uri()).listen("t0k", &inbox).await;
        server.await.unwrap();

        match failed {
            Failed::Refused(why) => assert!(why.contains("4004"), "{why}"),
            other => panic!("{other:?}"),
        }
        let heard = heard.lock().unwrap();
        let got: Vec<_> = heard
            .iter()
            .map(|m| (m.id.as_str(), m.sender.as_str(), m.text.as_str()))
            .collect();
        assert_eq!(got, [(DM_ID, "42", "buy 1"), ("10", "42", "again")]);
        assert_eq!(heard[0].at_utc, DM_AT);
    }

    #[tokio::test]
    async fn an_unacknowledged_heartbeat_drops_the_socket_and_resumes() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = format!("ws://{}", listener.local_addr().unwrap());
        let api = MockServer::start().await;
        gateway_bot(&api, &gateway, 1000).await;

        let _still = hold_clock();
        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            hello(&mut ws, QUIET).await;
            assert_eq!(hear(&mut ws).await["op"], 2);
            say(
                &mut ws,
                json!({ "op": 0, "s": 1, "t": "READY", "d": { "session_id": "sess", "resume_gateway_url": gateway } }),
            )
            .await;
            // A requested heartbeat, sent only once READY before it is read.
            say(&mut ws, json!({ "op": 1 })).await;
            assert_eq!(hear(&mut ws).await, json!({ "op": 1, "d": 1 }));
            // No op 11: at its next beat the client drops the socket without a close frame.
            let period = Duration::from_millis(QUIET);
            tokio::time::advance(period).await;
            assert_eq!(hear(&mut ws).await["op"], 1);
            tokio::time::advance(period).await;
            assert_eq!(try_hear(&mut ws).await, None);

            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            hello(&mut ws, QUIET).await;
            let resume = hear(&mut ws).await;
            assert_eq!(resume["op"], 6);
            assert_eq!(resume["d"]["seq"], 1);
            ws.close(Some(CloseFrame {
                code: CloseCode::Library(4004),
                reason: "done".into(),
            }))
            .await
            .unwrap();
            let _ = ws.next().await;
        });

        let failed = Discord::at(&api.uri())
            .listen("t0k", &Inbox::new(|_| {}))
            .await;
        server.await.unwrap();
        assert!(matches!(failed, Failed::Refused(_)), "{failed:?}");
    }

    #[tokio::test]
    async fn an_invalid_session_ends_the_run_for_a_fresh_start() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = format!("ws://{}", listener.local_addr().unwrap());
        let api = MockServer::start().await;
        gateway_bot(&api, &gateway, 1000).await;
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            hello(&mut ws, QUIET).await;
            hear(&mut ws).await;
            say(&mut ws, json!({ "op": 9, "d": false })).await;
            let _ = ws.next().await;
        });
        let failed = Discord::at(&api.uri())
            .listen("t0k", &Inbox::new(|_| {}))
            .await;
        assert!(matches!(failed, Failed::Unreached(_)), "{failed:?}");
    }

    struct NotifyAck(Arc<Notify>);

    impl Respond for NotifyAck {
        fn respond(&self, _request: &Request) -> ResponseTemplate {
            self.0.notify_one();
            ResponseTemplate::new(204)
        }
    }

    fn interaction(seq: u64, d: Value) -> Value {
        json!({ "op": 0, "s": seq, "t": "INTERACTION_CREATE", "d": d })
    }

    #[tokio::test]
    async fn an_owners_press_is_heard_and_the_callback_is_posted() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = format!("ws://{}", listener.local_addr().unwrap());
        let api = MockServer::start().await;
        gateway_bot(&api, &gateway, 1000).await;
        let acked = Arc::new(Notify::new());
        Mock::given(method("POST"))
            .and(path(format!("/interactions/{DM_ID}/itok/callback")))
            .and(body_json(
                json!({ "type": 7, "data": { "components": [] } }),
            ))
            .respond_with(NotifyAck(acked.clone()))
            .expect(1)
            .mount(&api)
            .await;

        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = accept_async(tcp).await.unwrap();
            hello(&mut ws, QUIET).await;
            hear(&mut ws).await;
            say(
                &mut ws,
                json!({ "op": 0, "s": 1, "t": "READY", "d": { "session_id": "sess", "resume_gateway_url": gateway } }),
            )
            .await;
            say(
                &mut ws,
                interaction(
                    2,
                    json!({
                        "id": DM_ID,
                        "type": 3,
                        "token": "itok",
                        "user": { "id": "42" },
                        "data": { "component_type": 2, "custom_id": "yes abcde" },
                    }),
                ),
            )
            .await;
            say(
                &mut ws,
                interaction(
                    3,
                    json!({
                        "id": "1455000000000000001",
                        "guild_id": "7",
                        "type": 3,
                        "token": "gtok",
                        "user": { "id": "42" },
                        "data": { "component_type": 2, "custom_id": "yes abcde" },
                    }),
                ),
            )
            .await;
            tokio::time::timeout(HANG, acked.notified())
                .await
                .expect("callback POST was not sent");
            ws.close(Some(CloseFrame {
                code: CloseCode::Library(4004),
                reason: "done".into(),
            }))
            .await
            .unwrap();
            let _ = ws.next().await;
        });

        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        let inbox = Inbox::new(move |m| sink.lock().unwrap().push(m));
        let failed = Discord::at(&api.uri()).listen("t0k", &inbox).await;
        server.await.unwrap();
        assert!(matches!(failed, Failed::Refused(_)), "{failed:?}");

        let requests = api.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);

        let heard = heard.lock().unwrap();
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0].id, DM_ID);
        assert_eq!(heard[0].sender, "42");
        assert_eq!(heard[0].at_utc, DM_AT);
        assert_eq!(heard[0].text, "yes abcde");
    }

    /// `GET /gateway/bot` answering `gateway` and `remaining` session starts, resetting in a minute.
    async fn gateway_bot(api: &MockServer, gateway: &str, remaining: u64) {
        let limit = json!({
            "total": 1000, "remaining": remaining, "reset_after": 60_000, "max_concurrency": 1,
        });
        gateway_limited(api, gateway, limit).await;
    }

    async fn gateway_limited(api: &MockServer, gateway: &str, limit: Value) {
        let bot = json!({ "url": gateway, "shards": 1, "session_start_limit": limit });
        Mock::given(method("GET"))
            .and(path("/gateway/bot"))
            .and(header("Authorization", "Bot t0k"))
            .respond_with(ResponseTemplate::new(200).set_body_json(bot))
            .mount(api)
            .await;
    }

    #[tokio::test]
    async fn a_rerun_after_a_failed_identify_waits_before_identifying_again() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gateway = format!("ws://{}", listener.local_addr().unwrap());
        let api = MockServer::start().await;
        gateway_bot(&api, &gateway, 1000).await;
        let identifies = Arc::new(Mutex::new(0));
        let seen = identifies.clone();
        tokio::spawn(async move {
            loop {
                let (tcp, _) = listener.accept().await.unwrap();
                let mut ws = accept_async(tcp).await.unwrap();
                say(
                    &mut ws,
                    json!({ "op": 10, "d": { "heartbeat_interval": 40_000 } }),
                )
                .await;
                if hear(&mut ws).await["op"] == 2 {
                    *seen.lock().unwrap() += 1;
                }
            }
        });

        let _still = hold_clock();
        let discord = Discord::at(&api.uri());
        let inbox = Inbox::new(|_| {});
        let failed = discord.listen("t0k", &inbox).await;
        assert!(matches!(failed, Failed::Unreached(_)), "{failed:?}");
        // The kernel reruns `run` at once here, as it would after its own wait.
        let mut rerun = std::pin::pin!(discord.listen("t0k", &inbox));
        waits_out(IDENTIFY_BACKOFF, &mut rerun, &api, "a failed identify").await;
        assert_eq!(*identifies.lock().unwrap(), 1);
        let failed = rerun.await;
        assert!(matches!(failed, Failed::Unreached(_)), "{failed:?}");
        assert_eq!(*identifies.lock().unwrap(), 2, "once its wait was out");
    }

    /// A reset Discord names is waited out by the kernel's rerun.
    #[tokio::test]
    async fn no_session_starts_left_says_when_it_connects_again_without_identifying() {
        let _still = hold_clock();
        for (case, limit, says, waits) in [
            (
                "a reset in a minute",
                json!({ "total": 1000, "remaining": 0, "reset_after": 60_000, "max_concurrency": 1 }),
                "1 min",
                true,
            ),
            (
                "no reset named",
                json!({ "total": 1000, "remaining": 0, "max_concurrency": 1 }),
                "named no reset",
                false,
            ),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let gateway = format!("ws://{}", listener.local_addr().unwrap());
            let api = MockServer::start().await;
            gateway_limited(&api, &gateway, limit).await;

            let discord = Discord::at(&api.uri());
            let inbox = Inbox::new(|_| {});
            match discord.listen("t0k", &inbox).await {
                Failed::Unreached(why) => assert!(why.contains(says), "{case}: {why}"),
                other => panic!("{case}: {other:?}"),
            }
            assert_eq!(api.received_requests().await.unwrap().len(), 1, "{case}");
            let mut rerun = std::pin::pin!(discord.listen("t0k", &inbox));
            if waits {
                waits_out(Duration::from_secs(60), &mut rerun, &api, case).await;
            }
            // The gateway's first connection is the test's own.
            let marker = TcpStream::connect(listener.local_addr().unwrap());
            let marker = marker.await.unwrap().local_addr().unwrap();
            let (_, first) = listener.accept().await.unwrap();
            assert_eq!(first, marker, "{case}: connected to the gateway");
        }
    }

    #[test]
    fn pressed_filters_to_dm_button_interactions() {
        let base = json!({
            "id": DM_ID,
            "type": 3,
            "token": "itok",
            "user": { "id": "42" },
            "data": { "component_type": 2, "custom_id": "yes abcde" },
        });
        let (inbound, path) = pressed(&base).expect("DM button press");
        assert_eq!(inbound.id, DM_ID);
        assert_eq!(inbound.sender, "42");
        assert_eq!(inbound.at_utc, DM_AT);
        assert_eq!(inbound.text, "yes abcde");
        assert_eq!(path, format!("/interactions/{DM_ID}/itok/callback"));

        let mut guild = base.clone();
        guild["guild_id"] = json!("7");
        assert!(pressed(&guild).is_none());

        let mut slash_cmd = base.clone();
        slash_cmd["type"] = json!(2);
        assert!(pressed(&slash_cmd).is_none());

        let mut select_menu = base;
        select_menu["data"]["component_type"] = json!(3);
        assert!(pressed(&select_menu).is_none());
    }
}
