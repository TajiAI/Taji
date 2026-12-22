//! A direct message with the user's own Slack app over Socket Mode, both ways.

#![forbid(unsafe_code)]

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::time::Duration;
use taji_plugin::channel::{
    Caps, Channel, Frame, Hold, Inbound, Inbox, Linked, Outbound, Secret, Tone,
};
use taji_plugin::report::{Failed, Report};
use taji_plugin::{Build, Manifest, Plugin, async_trait};
use tokio_tungstenite::tungstenite::Message;

const API: &str = "https://slack.com/api";

pub struct Slack {
    api: String,
    http: reqwest::Client,
    hold: Hold,
}

impl Default for Slack {
    fn default() -> Self {
        Self::at(API)
    }
}

impl Slack {
    /// Against another Web API root (a test's fake).
    pub fn at(api: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .expect("reqwest client");
        Self {
            api: api.trim_end_matches('/').into(),
            http,
            hold: Hold::default(),
        }
    }

    /// A 429 holds every later call of the arm ([`Hold`]): waiting here would hold the kernel's send for as long as
    /// Slack asks.
    async fn call(&self, method: &str, token: &str, body: Option<Body>) -> Result<Value, Failed> {
        self.hold.check("Slack")?;
        let req = self
            .http
            .post(format!("{}/{method}", self.api))
            .bearer_auth(token);
        let req = match body {
            Some(Body::Json(v)) => req.json(&v),
            Some(Body::Form(f)) => req.form(&f),
            None => req,
        };
        let res = req
            .send()
            .await
            .map_err(|e| Failed::Unreached(format!("Slack {method}: {}", e.without_url())))?;
        if res.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let retry_after = res.headers().get(reqwest::header::RETRY_AFTER);
            return Err(self.hold.limited(
                &format!("Slack {method}: rate limited."),
                retry_after.and_then(|v| v.to_str().ok()),
            ));
        }
        let res: Value = res
            .json()
            .await
            .map_err(|e| Failed::Unreached(format!("Slack {method}: {}", e.without_url())))?;
        if res["ok"].as_bool() == Some(true) {
            Ok(res)
        } else {
            let why = res["error"].as_str().unwrap_or("not ok");
            Err(Failed::Refused(format!("Slack {method}: {why}")))
        }
    }

    async fn dm(&self, bot: &str, owner: &str) -> Result<String, Failed> {
        let opened = self
            .call(
                "conversations.open",
                bot,
                Some(Body::Json(json!({ "users": owner }))),
            )
            .await?;
        text(&opened["channel"]["id"], "conversations.open")
    }

    async fn post(&self, bot: &str, body: Value) -> Result<String, Failed> {
        let posted = self
            .call("chat.postMessage", bot, Some(Body::Json(body)))
            .await?;
        text(&posted["ts"], "chat.postMessage")
    }

    /// One Socket Mode connection; `Ok` when Slack asked for a new one.
    async fn session(&self, app: &str, inbox: &Inbox) -> Result<(), Failed> {
        let opened = self.call("apps.connections.open", app, None).await?;
        let url = text(&opened["url"], "apps.connections.open")?;
        let (mut ws, _) = tokio_tungstenite::connect_async(url)
            .await
            .map_err(|e| Failed::Unreached(format!("Slack socket: {e}")))?;
        while let Some(frame) = ws.next().await {
            let frame = frame.map_err(|e| Failed::Unreached(format!("Slack socket: {e}")))?;
            let Message::Text(raw) = frame else { continue };
            let Ok(msg) = serde_json::from_str::<Value>(raw.as_str()) else {
                continue;
            };
            if msg["type"] == "disconnect" {
                // Socket Mode is off for the app: no new connection opens until the person turns it on.
                if msg["reason"] == "link_disabled" {
                    return Err(Failed::Refused(
                        "Slack: Socket Mode is off for this app. Turn it on, then link again."
                            .into(),
                    ));
                }
                return Ok(());
            }
            let Some(envelope) = msg["envelope_id"].as_str() else {
                continue;
            };
            ws.send(Message::text(
                json!({ "envelope_id": envelope }).to_string(),
            ))
            .await
            .map_err(|e| Failed::Unreached(format!("Slack socket: {e}")))?;
            match msg["type"].as_str() {
                Some("events_api") => {
                    if let Some(inbound) = dm_from(&msg["payload"]["event"]) {
                        inbox.heard(inbound);
                    }
                }
                Some("interactive") => {
                    if let Some((inbound, response)) = pressed(&msg["payload"]) {
                        inbox.heard(inbound);
                        if let Some((url, body)) = response
                            && let Some(msg) = self.clear_buttons(url, body).await
                        {
                            eprintln!("{msg}");
                        }
                    }
                }
                _ => {}
            }
        }
        Err(Failed::Unreached("Slack socket closed".into()))
    }

    async fn clear_buttons(&self, url: &str, body: Value) -> Option<String> {
        match self.http.post(url).json(&body).send().await {
            Ok(res) if res.status().is_success() => None,
            Ok(res) => Some(format!("Slack response_url: {}", res.status())),
            Err(e) => Some(format!("Slack response_url: {}", e.without_url())),
        }
    }
}

enum Body {
    Json(Value),
    Form(Vec<(&'static str, String)>),
}

fn text(v: &Value, method: &str) -> Result<String, Failed> {
    v.as_str()
        .map(str::to_owned)
        .ok_or_else(|| Failed::Unreached(format!("Slack {method}: unexpected reply")))
}

fn field<'a>(secret: &'a Secret, name: &str) -> Result<&'a str, Failed> {
    secret
        .get(name)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Failed::Refused(format!("Slack needs {name}")))
}

fn refused_as(word: &'static str) -> impl FnOnce(Failed) -> Failed {
    move |e| match e {
        Failed::Refused(_) => Failed::Word(word.into()),
        other => other,
    }
}

/// The owner's DM text, else none: another channel type, a bot's message (this app's own sends included) and any
/// subtype (an edit, a file share) are dropped. Slack authenticated `user` on the app-token connection.
fn dm_from(event: &Value) -> Option<Inbound> {
    if event["type"] != "message"
        || event["channel_type"] != "im"
        || event.get("bot_id").is_some()
        || event.get("subtype").is_some()
    {
        return None;
    }
    let ts = event["ts"].as_str()?;
    Some(Inbound {
        id: format!("{}:{ts}", event["channel"].as_str()?),
        sender: event["user"].as_str()?.to_owned(),
        at_utc: ts.split('.').next()?.parse().ok()?,
        text: event["text"].as_str()?.to_owned(),
    })
}

/// A button tap in a `block_actions` payload, plus the `response_url` update that strips the
/// `actions` block. Slack authenticated `user` on the app-token connection.
fn pressed(payload: &Value) -> Option<(Inbound, Option<(&str, Value)>)> {
    if payload["type"] != "block_actions" {
        return None;
    }
    let action = payload["actions"].get(0)?;
    let ts = action["action_ts"].as_str()?;
    let inbound = Inbound {
        id: format!("{}:{ts}", payload["container"]["channel_id"].as_str()?),
        sender: payload["user"]["id"].as_str()?.to_owned(),
        at_utc: ts.split('.').next()?.parse().ok()?,
        text: action["value"].as_str()?.to_owned(),
    };
    let response = payload["response_url"]
        .as_str()
        .filter(|u| !u.is_empty())
        .map(|url| {
            let text = payload["message"]["text"].as_str().unwrap_or_default();
            let blocks: Vec<Value> = payload["message"]["blocks"]
                .as_array()
                .map(|bs| {
                    bs.iter()
                        .filter(|b| b["type"] != "actions")
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            (
                url,
                json!({
                    "replace_original": true,
                    "text": text,
                    "blocks": blocks,
                }),
            )
        });
    Some((inbound, response))
}

impl Plugin for Slack {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.channel(Self::default());
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

#[async_trait]
impl Channel for Slack {
    fn id(&self) -> &'static str {
        "slack"
    }

    fn name(&self) -> &'static str {
        "Slack"
    }

    fn fields(&self) -> &'static [&'static str] {
        &["app_token", "bot_token"]
    }

    fn caps(&self) -> Caps {
        Caps {
            inbound: true,
            images: true,
            // `markdown_text` and the `markdown` block each cap at 12,000
            // (https://docs.slack.dev/reference/methods/chat.postMessage).
            text_limit: 12_000,
        }
    }

    async fn link(&self, secret: Secret, report: &Report) -> Result<Linked, Failed> {
        report.at("type");
        let bot = field(&secret, "bot_token")?;
        let app = field(&secret, "app_token")?;
        self.call("auth.test", bot, None)
            .await
            .map_err(refused_as("invalid_key"))?;
        self.call("apps.connections.open", app, None)
            .await
            .map_err(refused_as("invalid_app_token"))?;
        Ok(Linked {
            secret,
            owner: None,
        })
    }

    async fn send(&self, secret: &Secret, owner: &str, msg: &Outbound) -> Result<String, Failed> {
        let bot = field(secret, "bot_token")?;
        let channel = self.dm(bot, owner).await?;
        let Some(png) = &msg.image else {
            return self
                .post(
                    bot,
                    json!({ "channel": channel, "markdown_text": msg.text }),
                )
                .await;
        };
        let posted = if msg.text.is_empty() {
            None
        } else {
            Some(
                self.post(
                    bot,
                    json!({ "channel": channel, "markdown_text": msg.text }),
                )
                .await?,
            )
        };
        let slot = self
            .call(
                "files.getUploadURLExternal",
                bot,
                Some(Body::Form(vec![
                    ("filename", "taji.png".into()),
                    ("length", png.len().to_string()),
                ])),
            )
            .await?;
        let url = text(&slot["upload_url"], "files.getUploadURLExternal")?;
        let id = text(&slot["file_id"], "files.getUploadURLExternal")?;
        let put = self
            .http
            .post(url)
            .body(png.clone())
            .send()
            .await
            .map_err(|e| Failed::Unreached(format!("Slack upload: {}", e.without_url())))?;
        if !put.status().is_success() {
            return Err(Failed::Refused(format!("Slack upload: {}", put.status())));
        }
        let done = json!({ "files": [{ "id": id, "title": "taji.png" }], "channel_id": channel });
        self.call("files.completeUploadExternal", bot, Some(Body::Json(done)))
            .await?;
        // The upload's reply names no message `ts`: the file id stands for it only with no text.
        Ok(posted.unwrap_or(id))
    }

    async fn send_framed(
        &self,
        secret: &Secret,
        owner: &str,
        fallback: &str,
        frame: &Frame,
    ) -> Result<String, Failed> {
        let bot = field(secret, "bot_token")?;
        let channel = self.dm(bot, owner).await?;
        let mut blocks = vec![json!({
            "type": "markdown",
            "text": format!("**{}**\n{}", frame.title, frame.body),
        })];
        if !frame.replies.is_empty() {
            let elements: Vec<Value> = frame
                .replies
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let mut button = json!({
                        "type": "button",
                        "text": { "type": "plain_text", "text": r.label },
                        "action_id": format!("reply_{i}"),
                        "value": r.text,
                    });
                    match r.tone {
                        Tone::Yes => button["style"] = "primary".into(),
                        Tone::No => button["style"] = "danger".into(),
                        Tone::Plain => {}
                    }
                    button
                })
                .collect();
            blocks.push(json!({ "type": "actions", "elements": elements }));
        }
        self.post(
            bot,
            json!({ "channel": channel, "text": fallback, "blocks": blocks }),
        )
        .await
    }

    async fn run(&self, secret: Secret, inbox: Inbox) -> Failed {
        let app = match field(&secret, "app_token") {
            Ok(app) => app,
            Err(e) => return e,
        };
        loop {
            if let Err(e) = self.session(app, &inbox).await {
                return e;
            }
        }
    }
}

#[cfg(test)]
mod tests;
