//! A POST to your own URL, out only.

#![forbid(unsafe_code)]

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use std::time::Duration;
use taji_plugin::channel::{Caps, Channel, Hold, Inbox, Linked, Outbound, Secret};
use taji_plugin::report::{Failed, Report};
use taji_plugin::{Build, Manifest, Plugin, async_trait};

#[derive(Default)]
pub struct Webhook {
    hold: Hold,
}

impl Plugin for Webhook {
    fn manifest(&self) -> Manifest {
        Manifest::parse(include_str!("../taji-plugin.toml"))
    }

    fn build(&self, b: &mut Build) {
        b.channel(Self::default());
        b.mark(include_bytes!("../ui/mark.svg").as_slice());
    }
}

#[async_trait]
impl Channel for Webhook {
    fn id(&self) -> &'static str {
        "webhook"
    }

    fn name(&self) -> &'static str {
        "Webhook"
    }

    fn fields(&self) -> &'static [&'static str] {
        &["url"]
    }

    fn caps(&self) -> Caps {
        Caps {
            inbound: false,
            images: true,
            // Taji's own: a receiver documents no cap, and a program reads the body whole.
            text_limit: usize::MAX,
        }
    }

    async fn link(&self, secret: Secret, report: &Report) -> Result<Linked, Failed> {
        report.at("type");
        checked_url(&secret)?;
        self.send(
            &secret,
            "",
            &Outbound {
                text: "Linked to Taji.".into(),
                image: None,
            },
        )
        .await
        .map_err(|_| Failed::Word("send".into()))?;
        Ok(Linked {
            secret,
            owner: None,
        })
    }

    async fn send(&self, secret: &Secret, _owner: &str, msg: &Outbound) -> Result<String, Failed> {
        self.hold.check("The URL")?;
        let mut body = serde_json::json!({ "text": msg.text });
        if let Some(png) = &msg.image {
            body["image"] = B64.encode(png).into();
        }
        // reqwest errors carry the URL, which may hold a secret: say only what failed.
        let sent = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("reqwest client")
            .post(url_of(secret)?)
            .timeout(Duration::from_secs(10))
            .json(&body)
            .send()
            .await
            .map_err(unreached)?;
        let status = sent.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let retry_after = sent.headers().get(reqwest::header::RETRY_AFTER);
            return Err(self.hold.limited(
                &format!("the URL answered {status}."),
                retry_after.and_then(|v| v.to_str().ok()),
            ));
        }
        if !status.is_success() {
            return Err(Failed::Refused(format!("the URL answered {status}")));
        }
        let body = sent.bytes().await.map_err(unreached)?;
        // The body is optional: one that is not JSON carries no id.
        let reply: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
        Ok(match reply.get("id") {
            Some(serde_json::Value::String(id)) => id.clone(),
            Some(id) => id.to_string(),
            None => String::new(),
        })
    }

    async fn run(&self, _secret: Secret, _inbox: Inbox) -> Failed {
        Failed::Refused("out only".into())
    }
}

/// reqwest errors carry the URL, which may hold a secret: say only what failed.
fn unreached(e: reqwest::Error) -> Failed {
    Failed::Unreached(if e.is_timeout() {
        "timed out".into()
    } else {
        "could not reach the URL".into()
    })
}

fn checked_url(secret: &Secret) -> Result<reqwest::Url, Failed> {
    let url = url_of(secret)?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost"));
    match url.scheme() {
        "https" => Ok(url),
        "http" if local => Ok(url),
        _ => Err(Failed::Refused("url must be https".into())),
    }
}

fn url_of(secret: &Secret) -> Result<reqwest::Url, Failed> {
    secret
        .get("url")
        .and_then(|u| u.parse().ok())
        .ok_or_else(|| Failed::Refused("url is missing or not a URL".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use taji_plugin::report::Said;
    use wiremock::matchers::{body_json, method};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn secret(url: &str) -> Secret {
        Secret::from([("url".to_string(), url.to_string())])
    }

    fn text(text: &str) -> Outbound {
        Outbound {
            text: text.into(),
            image: None,
        }
    }

    #[tokio::test]
    async fn link_takes_https_and_local_http_only() {
        let w = Webhook::default();
        for ok in [
            "https://example.com/h?k=1",
            "http://127.0.0.1:9/h",
            "http://localhost/h",
        ] {
            assert!(checked_url(&secret(ok)).is_ok(), "{ok}");
        }
        for bad in ["http://example.com/h", "ftp://localhost/h", "nonsense", ""] {
            assert!(
                matches!(
                    w.link(secret(bad), &Report::new(|_| {})).await,
                    Err(Failed::Refused(_))
                ),
                "{bad}"
            );
        }
        assert!(matches!(
            w.link(Secret::new(), &Report::new(|_| {})).await,
            Err(Failed::Refused(_))
        ));
    }

    fn recorder() -> (Report, Arc<Mutex<Vec<Said>>>) {
        let log = Arc::new(Mutex::new(Vec::new()));
        let out = Arc::clone(&log);
        let report = Report::new(move |s| out.lock().unwrap().push(s));
        (report, log)
    }

    #[tokio::test]
    async fn link_posts_hello_and_links_on_2xx() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_json(serde_json::json!({ "text": "Linked to Taji." })))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let (report, log) = recorder();
        let linked = Webhook::default()
            .link(secret(&server.uri()), &report)
            .await
            .unwrap();
        assert!(linked.owner.is_none());
        assert_eq!(linked.secret, secret(&server.uri()));
        assert_eq!(*log.lock().unwrap(), vec![Said::At("type".into())]);
    }

    #[tokio::test]
    async fn link_refuses_with_send_when_url_returns_500() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(500))
            .expect(1)
            .mount(&server)
            .await;
        let (report, log) = recorder();
        let Err(Failed::Word(word)) = Webhook::default()
            .link(secret(&server.uri()), &report)
            .await
        else {
            panic!("expected Word(\"send\")");
        };
        assert_eq!(word, "send");
        assert_eq!(*log.lock().unwrap(), vec![Said::At("type".into())]);
    }

    #[tokio::test]
    async fn link_refuses_with_send_on_a_dead_port() {
        // Port 1 is never an ephemeral port, so no parallel test listens there.
        let (report, log) = recorder();
        let Err(Failed::Word(word)) = Webhook::default()
            .link(secret("http://127.0.0.1:1/h"), &report)
            .await
        else {
            panic!("expected Word(\"send\")");
        };
        assert_eq!(word, "send");
        assert_eq!(*log.lock().unwrap(), vec![Said::At("type".into())]);
    }

    #[tokio::test]
    async fn send_posts_text_and_base64_image_and_returns_the_id() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_json(
                serde_json::json!({ "text": "hi", "image": "iVBO" }),
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({ "id": "m1" })),
            )
            .expect(1)
            .mount(&server)
            .await;
        let msg = Outbound {
            text: "hi".into(),
            image: Some(vec![0x89, 0x50, 0x4e]),
        };
        let id = Webhook::default()
            .send(&secret(&server.uri()), "", &msg)
            .await
            .unwrap();
        assert_eq!(id, "m1");
    }

    #[tokio::test]
    async fn send_without_image_omits_the_field_and_without_id_returns_empty() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_json(serde_json::json!({ "text": "hi" })))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let id = Webhook::default()
            .send(&secret(&server.uri()), "", &text("hi"))
            .await
            .unwrap();
        assert_eq!(id, "");
    }

    #[tokio::test]
    async fn a_non_2xx_is_refused_without_the_url() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let url = format!("{}/secret-token", server.uri());
        let Err(Failed::Refused(e)) = Webhook::default().send(&secret(&url), "", &text("x")).await
        else {
            panic!("expected Refused");
        };
        assert!(e.contains("500") && !e.contains("secret-token") && !e.contains(&server.uri()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_url_times_out_without_the_url() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(30)))
            .mount(&server)
            .await;
        let url = format!("{}/secret-token", server.uri());
        let Err(Failed::Unreached(e)) =
            Webhook::default().send(&secret(&url), "", &text("x")).await
        else {
            panic!("expected Unreached");
        };
        assert_eq!(e, "timed out");
    }

    #[tokio::test]
    async fn a_body_that_stalls_after_a_2xx_times_out() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/secret-token", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut conn, _) = listener.accept().await.unwrap();
            let mut buf = [0; 4096];
            let _ = conn.read(&mut buf).await;
            conn.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n{")
                .await
                .unwrap();
            // Only the body's wait is skipped: time paused earlier fires the timeout before the headers.
            tokio::time::pause();
            while conn.read(&mut buf).await.is_ok_and(|n| n > 0) {}
        });
        let Err(Failed::Unreached(e)) =
            Webhook::default().send(&secret(&url), "", &text("x")).await
        else {
            panic!("expected Unreached");
        };
        assert_eq!(e, "timed out");
    }

    /// An hour's wait holds every send; one of 0 s has passed.
    #[tokio::test]
    async fn a_429_refuses_every_send_unsent_until_its_retry_after() {
        let server = MockServer::start().await;
        for wait in ["3600", "0"] {
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", wait))
                .up_to_n_times(1)
                .mount(&server)
                .await;
        }
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        let hook = Webhook::default();
        let url = secret(&server.uri());
        let Err(Failed::Unreached(why)) = hook.send(&url, "", &text("a")).await else {
            panic!("expected Unreached");
        };
        assert!(why.contains("waits 3600 s"), "{why}");
        let Err(Failed::Unreached(why)) = hook.send(&url, "", &text("b")).await else {
            panic!("expected Unreached");
        };
        assert!(why.contains("it sends again in"), "{why}");
        assert_eq!(server.received_requests().await.unwrap().len(), 1);

        let hook = Webhook::default();
        let Err(Failed::Unreached(why)) = hook.send(&url, "", &text("a")).await else {
            panic!("expected Unreached");
        };
        assert!(why.contains("waits 0 s"), "{why}");
        assert!(hook.send(&url, "", &text("c")).await.is_ok());
    }

    #[tokio::test]
    async fn a_body_that_is_not_json_is_a_send_with_no_id() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
            .mount(&server)
            .await;
        let id = Webhook::default()
            .send(&secret(&server.uri()), "", &text("x"))
            .await
            .unwrap();
        assert_eq!(id, "");
    }

    #[tokio::test]
    async fn an_unreachable_url_is_absent_from_the_error() {
        let url = "http://127.0.0.1:1/secret-token";
        let Err(Failed::Unreached(e)) = Webhook::default().send(&secret(url), "", &text("x")).await
        else {
            panic!("expected Unreached");
        };
        assert!(!e.contains("secret-token") && !e.contains("127.0.0.1"));
    }

    #[tokio::test]
    async fn redirects_are_not_followed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(wiremock::matchers::path("/start"))
            .respond_with(
                ResponseTemplate::new(307)
                    .insert_header("location", format!("{}/target", server.uri())),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(wiremock::matchers::path("/target"))
            .respond_with(ResponseTemplate::new(200))
            .expect(0)
            .mount(&server)
            .await;
        let url = format!("{}/start", server.uri());
        let Err(Failed::Refused(e)) = Webhook::default().send(&secret(&url), "", &text("x")).await
        else {
            panic!("expected Refused on 307 redirect");
        };
        assert!(e.contains("307"), "expected 307 in error, got: {e}");
    }
}
