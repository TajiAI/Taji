//! A direct message with your own Discord bot, both ways. Out is REST
//! (`send`), in is the Gateway (`gateway.rs`); the owner pairs by code, so `link`
//! names no owner.

#![forbid(unsafe_code)]

mod gateway;

use reqwest::multipart::{Form, Part};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use taji_plugin::channel::{
    Caps, Channel, Frame, Hold, Inbox, Linked, Markup, Outbound, Secret, Tone,
};
use taji_plugin::report::{Failed, Report};
use taji_plugin::{Build, Manifest, Plugin, async_trait};

const API: &str = "https://discord.com/api/v10";

/// `api` is the REST base; the Gateway URL comes from `GET {api}/gateway/bot`, so a test overrides both with one.
pub struct Discord {
    api: String,
    http: reqwest::Client,
    gate: Mutex<gateway::Gate>,
    hold: Hold,
    /// Each owner's DM channel, opened once per link.
    dms: Mutex<HashMap<String, String>>,
}

impl Default for Discord {
    fn default() -> Self {
        Self::at(API)
    }
}

impl Discord {
    pub fn at(api: &str) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!(
                "DiscordBot (https://github.com/TajiAI/Taji, ",
                env!("CARGO_PKG_VERSION"),
                ")"
            ))
            .timeout(Duration::from_secs(30))
            .build()
            .expect("reqwest client");
        Self {
            api: api.trim_end_matches('/').into(),
            http,
            gate: Default::default(),
            hold: Default::default(),
            dms: Default::default(),
        }
    }

    /// The JSON body of a 2xx. Discord's 50007 is `no_dm`. A 4xx but 429 is the platform saying no; anything else did not get through.
    /// A 429 holds every later call of the arm ([`Hold`]).
    async fn call(&self, token: &str, req: reqwest::RequestBuilder) -> Result<Value, Failed> {
        self.hold.check("Discord")?;
        let resp = req
            .header("Authorization", format!("Bot {token}"))
            .send()
            .await
            .map_err(|e| Failed::Unreached(format!("Discord: {}", e.without_url())))?;
        let status = resp.status();
        let retry_after = (resp.headers().get(reqwest::header::RETRY_AFTER))
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let body: Value = resp.json().await.unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(body);
        }
        if body["code"].as_u64() == Some(50007) {
            return Err(Failed::Word("no_dm".into()));
        }
        let why = format!(
            "Discord answered {status}: {}",
            body["message"].as_str().unwrap_or("no reason given")
        );
        Err(if status.as_u16() == 429 {
            self.hold.limited(&why, retry_after.as_deref())
        } else if status.is_client_error() {
            Failed::Refused(why)
        } else {
            Failed::Unreached(why)
        })
    }

    /// The DM channel with `owner`, opened once: Discord warns that opening DMs quickly rate-limits a bot.
    async fn dm(&self, token: &str, owner: &str) -> Result<String, Failed> {
        if let Some(channel) = held(&self.dms).get(owner) {
            return Ok(channel.clone());
        }
        let dm = self
            .call(
                token,
                self.http
                    .post(format!("{}/users/@me/channels", self.api))
                    .json(&json!({ "recipient_id": owner })),
            )
            .await?;
        let channel = dm["id"]
            .as_str()
            .ok_or_else(|| Failed::Unreached("Discord returned no DM channel.".into()))?;
        held(&self.dms).insert(owner.into(), channel.into());
        Ok(channel.into())
    }

    async fn post_message(
        &self,
        secret: &Secret,
        owner: &str,
        build: impl FnOnce(reqwest::RequestBuilder) -> reqwest::RequestBuilder,
    ) -> Result<String, Failed> {
        let token = token(secret)?;
        let channel = self.dm(token, owner).await?;
        let req = build(
            self.http
                .post(format!("{}/channels/{channel}/messages", self.api)),
        );
        let sent = self.call(token, req).await?;
        sent["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| Failed::Unreached("Discord returned no message id.".into()))
    }
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

fn token(secret: &Secret) -> Result<&str, Failed> {
    secret
        .get("token")
        .map(String::as_str)
        .ok_or_else(|| Failed::Refused("Discord needs the bot's token.".into()))
}

impl Plugin for Discord {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.channel(Self::default());
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

#[async_trait]
impl Channel for Discord {
    fn id(&self) -> &'static str {
        "discord"
    }

    fn name(&self) -> &'static str {
        "Discord"
    }

    fn fields(&self) -> &'static [&'static str] {
        &["token"]
    }

    fn caps(&self) -> Caps {
        Caps {
            inbound: true,
            images: true,
            // `content` takes "up to 2000 characters":
            // https://docs.discord.com/developers/resources/message#create-message
            text_limit: 2000,
        }
    }

    fn markup(&self) -> Markup {
        Markup::Discord
    }

    async fn link(&self, secret: Secret, report: &Report) -> Result<Linked, Failed> {
        report.at("type");
        self.gate().forget_session();
        held(&self.dms).clear();
        self.call(
            token(&secret)?,
            self.http.get(format!("{}/users/@me", self.api)),
        )
        .await
        .map_err(|e| match e {
            Failed::Refused(_) => Failed::Word("invalid_key".into()),
            other => other,
        })?;
        Ok(Linked {
            secret,
            owner: None,
        })
    }

    async fn send(&self, secret: &Secret, owner: &str, msg: &Outbound) -> Result<String, Failed> {
        self.post_message(secret, owner, |req| match &msg.image {
            None => req.json(&json!({ "content": msg.text })),
            Some(png) => {
                let payload = json!({
                    "content": msg.text,
                    "attachments": [{ "id": 0, "filename": "taji.png" }],
                });
                let file = Part::bytes(png.clone())
                    .file_name("taji.png")
                    .mime_str("image/png")
                    .expect("a fixed mime type");
                req.multipart(
                    Form::new()
                        .text("payload_json", payload.to_string())
                        .part("files[0]", file),
                )
            }
        })
        .await
    }

    async fn send_framed(
        &self,
        secret: &Secret,
        owner: &str,
        _text: &str,
        frame: &Frame,
    ) -> Result<String, Failed> {
        // The title is the message's own text, what a notification previews; the embed holds the rest.
        let mut body = Map::from_iter([("content".into(), json!(frame.title))]);
        if !frame.body.is_empty() {
            body.insert("embeds".into(), json!([{ "description": frame.body }]));
        }
        if !frame.replies.is_empty() {
            let buttons: Vec<Value> = frame
                .replies
                .iter()
                .map(|r| {
                    let style = match r.tone {
                        Tone::Yes => 3,
                        Tone::Plain => 2,
                        Tone::No => 4,
                    };
                    json!({
                        "type": 2,
                        "style": style,
                        "label": r.label,
                        "custom_id": r.text,
                    })
                })
                .collect();
            body.insert(
                "components".into(),
                json!([{ "type": 1, "components": buttons }]),
            );
        }
        self.post_message(secret, owner, |req| req.json(&Value::Object(body)))
            .await
    }

    // https://discord.com/developers/docs/resources/channel#trigger-typing-indicator: 10 s, or until the next message.
    async fn typing(&self, secret: &Secret, owner: &str) -> Result<(), Failed> {
        let token = token(secret)?;
        let channel = self.dm(token, owner).await?;
        self.call(
            token,
            self.http
                .post(format!("{}/channels/{channel}/typing", self.api)),
        )
        .await
        .map(drop)
    }

    async fn run(&self, secret: Secret, inbox: Inbox) -> Failed {
        match token(&secret) {
            Ok(token) => self.listen(token, &inbox).await,
            Err(failed) => failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn secret() -> Secret {
        Secret::from([("token".to_string(), "t0k".to_string())])
    }

    fn text(s: &str) -> Outbound {
        Outbound {
            text: s.into(),
            image: None,
        }
    }

    async fn dm_opened(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path("/users/@me/channels"))
            .and(header("Authorization", "Bot t0k"))
            .and(body_json(json!({ "recipient_id": "42" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "900" })))
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn link_proves_the_token_and_names_no_owner() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/users/@me"))
            .and(header("Authorization", "Bot t0k"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "id": "1", "username": "taji-bot" })),
            )
            .mount(&server)
            .await;
        let reported = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = reported.clone();
        let linked = Discord::at(&server.uri())
            .link(
                secret(),
                &Report::new(move |said| seen.lock().unwrap().push(said)),
            )
            .await
            .unwrap();
        assert_eq!(
            reported.lock().unwrap().first(),
            Some(&taji_plugin::report::Said::At("type".into()))
        );
        assert_eq!(linked.owner, None);
        assert_eq!(linked.secret, secret());
    }

    #[tokio::test]
    async fn link_with_a_refused_token_is_refused_and_a_dead_host_is_unreached() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/users/@me"))
            .respond_with(
                ResponseTemplate::new(401).set_body_json(json!({ "message": "401: Unauthorized" })),
            )
            .mount(&server)
            .await;
        match Discord::at(&server.uri())
            .link(secret(), &Report::new(|_| {}))
            .await
        {
            Err(Failed::Word(word)) => assert_eq!(word, "invalid_key"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            Discord::at(&server.uri())
                .link(Secret::new(), &Report::new(|_| {}))
                .await,
            Err(Failed::Refused(_))
        ));
        assert!(matches!(
            Discord::at("http://127.0.0.1:1")
                .link(secret(), &Report::new(|_| {}))
                .await,
            Err(Failed::Unreached(_))
        ));
    }

    #[tokio::test]
    async fn send_opens_the_dm_then_posts_the_text() {
        let server = MockServer::start().await;
        dm_opened(&server).await;
        Mock::given(method("POST"))
            .and(path("/channels/900/messages"))
            .and(header("Authorization", "Bot t0k"))
            .and(body_json(json!({ "content": "hello" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "777" })))
            .mount(&server)
            .await;
        let id = Discord::at(&server.uri())
            .send(&secret(), "42", &text("hello"))
            .await
            .unwrap();
        assert_eq!(id, "777");
    }

    #[tokio::test]
    async fn typing_opens_the_dm_then_triggers_its_indicator() {
        let server = MockServer::start().await;
        dm_opened(&server).await;
        Mock::given(method("POST"))
            .and(path("/channels/900/typing"))
            .and(header("Authorization", "Bot t0k"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        Discord::at(&server.uri())
            .typing(&secret(), "42")
            .await
            .unwrap();
    }

    fn opened_dms(requests: &[wiremock::Request]) -> usize {
        requests
            .iter()
            .filter(|r| r.url.path() == "/users/@me/channels")
            .count()
    }

    #[tokio::test]
    async fn the_dm_opens_once_per_owner_until_a_new_link() {
        let server = MockServer::start().await;
        dm_opened(&server).await;
        Mock::given(method("POST"))
            .and(path("/channels/900/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "777" })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/channels/900/typing"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/users/@me"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "1" })))
            .mount(&server)
            .await;
        let discord = Discord::at(&server.uri());
        discord.typing(&secret(), "42").await.unwrap();
        discord.send(&secret(), "42", &text("a")).await.unwrap();
        discord.send(&secret(), "42", &text("b")).await.unwrap();
        assert_eq!(opened_dms(&server.received_requests().await.unwrap()), 1);

        discord.link(secret(), &Report::new(|_| {})).await.unwrap();
        discord.send(&secret(), "42", &text("c")).await.unwrap();
        assert_eq!(opened_dms(&server.received_requests().await.unwrap()), 2);
    }

    /// An hour's wait holds every call; one of 0 s has passed.
    #[tokio::test]
    async fn a_429_refuses_every_call_unsent_until_its_retry_after() {
        let server = MockServer::start().await;
        dm_opened(&server).await;
        for wait in ["3600", "0"] {
            Mock::given(method("POST"))
                .and(path("/channels/900/messages"))
                .respond_with(
                    ResponseTemplate::new(429)
                        .insert_header("Retry-After", wait)
                        .set_body_json(json!({
                            "message": "You are being rate limited.", "retry_after": 0.64, "global": false,
                        })),
                )
                .up_to_n_times(1)
                .mount(&server)
                .await;
        }
        Mock::given(method("POST"))
            .and(path("/channels/900/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "777" })))
            .mount(&server)
            .await;
        let discord = Discord::at(&server.uri());
        match discord.send(&secret(), "42", &text("a")).await {
            Err(Failed::Unreached(why)) => assert!(why.contains("waits 3600 s"), "{why}"),
            other => panic!("{other:?}"),
        }
        let sent = server.received_requests().await.unwrap().len();
        match discord.send(&secret(), "42", &text("b")).await {
            Err(Failed::Unreached(why)) => assert!(why.contains("it sends again in"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            discord.typing(&secret(), "42").await,
            Err(Failed::Unreached(_))
        ));
        assert_eq!(server.received_requests().await.unwrap().len(), sent);

        let discord = Discord::at(&server.uri());
        match discord.send(&secret(), "42", &text("a")).await {
            Err(Failed::Unreached(why)) => assert!(why.contains("waits 0 s"), "{why}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            discord.send(&secret(), "42", &text("c")).await.unwrap(),
            "777"
        );
    }

    #[tokio::test]
    async fn send_with_a_picture_is_a_multipart_with_the_png() {
        let server = MockServer::start().await;
        dm_opened(&server).await;
        Mock::given(method("POST"))
            .and(path("/channels/900/messages"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "778" })))
            .mount(&server)
            .await;
        let png = vec![0x89, b'P', b'N', b'G', 1, 2, 3];
        let msg = Outbound {
            text: "AAPL".into(),
            image: Some(png.clone()),
        };
        assert_eq!(
            Discord::at(&server.uri())
                .send(&secret(), "42", &msg)
                .await
                .unwrap(),
            "778"
        );
        let posted = &server.received_requests().await.unwrap()[1];
        let kind = posted
            .headers
            .get("content-type")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(kind.starts_with("multipart/form-data"), "{kind}");
        let has = |needle: &[u8]| posted.body.windows(needle.len()).any(|w| w == needle);
        assert!(has(b"name=\"payload_json\"") && has(b"\"filename\":\"taji.png\""));
        assert!(has(b"name=\"files[0]\"") && has(b"image/png") && has(&png));
    }

    #[tokio::test]
    async fn send_to_a_user_discord_will_not_let_the_bot_dm_is_refused() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/users/@me/channels"))
            .respond_with(
                ResponseTemplate::new(403).set_body_json(json!({ "message": "Missing Access" })),
            )
            .mount(&server)
            .await;
        match Discord::at(&server.uri())
            .send(&secret(), "42", &text("x"))
            .await
        {
            Err(Failed::Refused(why)) => assert!(why.contains("Missing Access"), "{why}"),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn send_to_an_owner_who_shares_no_server_is_no_dm() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/users/@me/channels"))
            .respond_with(ResponseTemplate::new(400).set_body_json(
                json!({ "code": 50007, "message": "Cannot send messages to this user" }),
            ))
            .mount(&server)
            .await;
        match Discord::at(&server.uri())
            .send(&secret(), "42", &text("x"))
            .await
        {
            Err(Failed::Word(word)) => assert_eq!(word, "no_dm"),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_frame_is_an_embed_with_a_button_per_reply() {
        use taji_plugin::channel::Reply;

        let discord_default = Discord::default();
        assert_eq!(discord_default.markup(), Markup::Discord);

        let server = MockServer::start().await;
        dm_opened(&server).await;
        Mock::given(method("POST"))
            .and(path("/channels/900/messages"))
            .and(header("Authorization", "Bot t0k"))
            .and(body_json(json!({
                "content": "Allow `Bash`?",
                "embeds": [{ "description": "ls" }],
                "components": [{
                    "type": 1,
                    "components": [
                        { "type": 2, "style": 3, "label": "Yes", "custom_id": "yes abcde" },
                        { "type": 2, "style": 2, "label": "Always", "custom_id": "always abcde" },
                        { "type": 2, "style": 4, "label": "No", "custom_id": "no abcde" }
                    ]
                }]
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "779" })))
            .expect(1)
            .mount(&server)
            .await;
        let frame = Frame {
            title: "Allow `Bash`?".into(),
            body: "ls".into(),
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
        let id = Discord::at(&server.uri())
            .send_framed(&secret(), "42", "Allow Bash?", &frame)
            .await
            .unwrap();
        assert_eq!(id, "779");

        let bare_server = MockServer::start().await;
        dm_opened(&bare_server).await;
        Mock::given(method("POST"))
            .and(path("/channels/900/messages"))
            .and(header("Authorization", "Bot t0k"))
            .and(body_json(json!({ "content": "Time alert: 09:35 ET" })))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "780" })))
            .expect(1)
            .mount(&bare_server)
            .await;
        let bare = Frame {
            title: "Time alert: 09:35 ET".into(),
            body: String::new(),
            replies: vec![],
        };
        let id = Discord::at(&bare_server.uri())
            .send_framed(&secret(), "42", "", &bare)
            .await
            .unwrap();
        assert_eq!(id, "780");
    }
}
