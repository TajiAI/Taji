//! The update notice: the version the update page names, asked once at boot
//! and every 24 h after, read on the root as `update` while it is newer than
//! this kernel's own. The page is
//! the `update_url` setting, else the URL a packager built in
//! (`TAJI_UPDATE_URL`, GitHub's latest-release API); a source build has none,
//! and the setting `""` is none: nothing is asked and no notice shows. The
//! answer names its version as `version`, else as `tag_name` (GitHub's), a
//! leading `v` dropped. The ask is a bare GET carrying only `User-Agent:
//! taji/<version>` (GitHub refuses a request without one) and an `Accept`,
//! nothing about the user, and it installs nothing. `TAJI_NO_UPDATE_CHECK=1`
//! turns the ask off, and every gate sets it.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use crate::wire::ws::Stamper;
use serde_json::Value;
use taji_trading::ModelEvent;

/// The setting naming the page that answers `{"version": "x.y.z"}` or a GitHub
/// release's `{"tag_name": "vx.y.z"}`; set, even to `""`, it overrides the build's.
pub(crate) const URL_SETTING: &str = "update_url";

/// The page a packager built in, as `VERSION` is.
const BUILD_URL: Option<&str> = option_env!("TAJI_UPDATE_URL");

/// An ask that has not answered by then has no answer.
const TIMEOUT: Duration = Duration::from_secs(10);

/// Between two asks, on the wall clock.
const EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// Between two wakes: a sleep of `EVERY` counts only awake time on macOS, so the
/// loop wakes hourly and asks when [`due`].
const WAKE: Duration = Duration::from_secs(60 * 60);

/// One per kernel: the state dir whose settings say where it asks, and the
/// newer version the last answer named.
pub struct Update {
    state: PathBuf,
    newer: Mutex<Option<String>>,
}

impl Update {
    #[must_use]
    pub fn new(state: PathBuf) -> Self {
        Self {
            state,
            newer: Mutex::new(None),
        }
    }

    /// The root's `update`: the [`Release`] while the last answer named a
    /// newer version than this kernel's, else `None`.
    #[must_use]
    pub fn node(&self) -> Option<Release> {
        node(
            self.newer
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_deref(),
        )
    }

    /// One ask, settled on the node, framed `update` when the node moved. An
    /// ask with no answer keeps what the last one heard, as does one with no
    /// `update_url` (nothing is fetched); an answer naming no newer version
    /// clears it.
    async fn check(&self, changes: &Stamper) {
        let Some(url) = page(&self.state, BUILD_URL) else {
            log::info!("update: not asked (no {URL_SETTING}, none built in)");
            return;
        };
        let body = match fetch(&url).await {
            Ok(body) => body,
            Err(e) => {
                log::info!("update: {url} did not answer ({e})");
                return;
            }
        };
        let named = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|answer| {
                let tag = answer["tag_name"]
                    .as_str()
                    .map(|tag| tag.strip_prefix('v').unwrap_or(tag));
                answer["version"].as_str().or(tag).map(str::to_string)
            });
        log::info!("update: {url} names {named:?}");
        let newer = named.filter(|version| newer(version, crate::VERSION));
        let mut held = self.newer.lock().unwrap_or_else(PoisonError::into_inner);
        if *held != newer {
            *held = newer;
            let _ = changes.send(ModelEvent::Changed {
                path: "update".into(),
            });
        }
    }
}

/// The boot's: one ask now and one every 24 h of wall-clock time, on `runtime` and off the boot
/// path, framed on `changes`; none at all under `TAJI_NO_UPDATE_CHECK=1`.
pub fn watch(update: Arc<Update>, changes: Stamper, runtime: &tokio::runtime::Handle) {
    if !asks(|name| std::env::var(name).ok()) {
        log::info!("update: not asked (TAJI_NO_UPDATE_CHECK=1)");
        return;
    }
    runtime.spawn(async move {
        let mut last = taji_types::clock::system_now();
        update.check(&changes).await;
        loop {
            tokio::time::sleep(WAKE).await;
            let now = taji_types::clock::system_now();
            if due(last, now) {
                last = now;
                update.check(&changes).await;
            }
        }
    });
}

/// Whether `EVERY` of wall-clock time has passed since `last`; a clock set back
/// before `last` asks at once.
fn due(last: SystemTime, now: SystemTime) -> bool {
    now.duration_since(last).map_or(true, |gone| gone >= EVERY)
}

/// Whether the kernel asks at all: `TAJI_NO_UPDATE_CHECK=1` is no, unset or
/// any other value yes.
fn asks(var: impl Fn(&str) -> Option<String>) -> bool {
    var("TAJI_NO_UPDATE_CHECK").as_deref() != Some("1")
}

/// The page to ask: the `update_url` setting when set (`""` asks nothing), else `build`.
fn page(state: &std::path::Path, build: Option<&str>) -> Option<String> {
    match crate::wire::settings::string_in(state, URL_SETTING) {
        Some(url) => Some(url).filter(|url| !url.is_empty()),
        None => build.map(str::to_string),
    }
}

/// `url`'s body, a status other than 2xx an error.
async fn fetch(url: &str) -> Result<String, reqwest::Error> {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(format!("taji/{}", crate::VERSION))
        .build()?
        .get(url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?
        .text()
        .await
}

/// Whether `named` is newer than `own`: three dotted numbers each, compared as
/// numbers left to right. Anything else is not newer.
fn newer(named: &str, own: &str) -> bool {
    matches!((numbers(named), numbers(own)), (Some(named), Some(own)) if named > own)
}

/// `x.y.z` as its three numbers; `None` for anything else — a fourth part, a
/// suffix, a sign, a space.
fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut parts = version.split('.');
    let mut numbers = [0; 3];
    for number in &mut numbers {
        let part = parts
            .next()
            .filter(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))?;
        *number = part.parse().ok()?;
    }
    parts.next().is_none().then_some(numbers)
}

/// A newer release than this kernel, as the update page names it.
#[derive(Clone, serde::Serialize, schemars::JsonSchema)]
pub struct Release {
    /// Its version, three dotted numbers.
    pub version: String,
}

/// The node from the newer version held, if any.
pub(crate) fn node(newer: Option<&str>) -> Option<Release> {
    newer.map(|version| Release {
        version: version.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::to_wire;
    use crate::wire::ws::Stamped;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    #[test]
    fn an_ask_is_due_after_24_h_of_wall_clock_however_few_wakes_ran() {
        let last = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let after = |secs| last + Duration::from_secs(secs);
        assert!(!due(last, after(0)));
        assert!(!due(last, after(EVERY.as_secs() - 1)));
        assert!(due(last, after(EVERY.as_secs())));
        assert!(due(last, after(EVERY.as_secs() * 3)));
        assert!(due(after(10), last), "a clock set back asks at once");
    }

    #[test]
    fn newer_is_three_numbers_compared_as_numbers_left_to_right() {
        for (named, own) in [
            ("0.1.1", "0.1.0"),
            ("0.2.0", "0.1.9"),
            ("1.0.0", "0.9.9"),
            ("0.10.0", "0.9.0"),
            ("0.1.10", "0.1.9"),
            ("0.1.01", "0.1.0"),
        ] {
            assert!(newer(named, own), "{named} over {own}");
        }
        for (named, own) in [
            ("0.1.0", "0.1.0"),
            ("0.0.9", "0.1.0"),
            ("0.9.0", "0.10.0"),
            ("0.1.0", "1.0.0"),
        ] {
            assert!(!newer(named, own), "{named} over {own}");
        }
    }

    #[test]
    fn anything_unparsable_is_not_newer() {
        for named in [
            "",
            "0.2",
            "0.2.0.1",
            "0.2.0-beta",
            "v0.2.0",
            " 0.2.0",
            "0.2.0 ",
            "+1.0.0",
            "0..2",
            "0.2.x",
            "1.2.3.",
            "99999999999999999999.0.0",
        ] {
            assert!(!newer(named, "0.1.0"), "{named:?}");
        }
        // Nor is anything newer than a version of its own that is not three numbers.
        assert!(!newer("9.9.9", "0.1.0-dev"));
    }

    #[test]
    fn the_node_is_the_newer_version_or_null() {
        assert_eq!(to_wire(node(None)), Value::Null);
        assert_eq!(to_wire(node(Some("0.2.0"))), json!({ "version": "0.2.0" }));
        let state = tempfile::tempdir().unwrap();
        assert_eq!(
            to_wire(Update::new(state.path().into()).node()),
            Value::Null
        );
    }

    /// Writes `settings.json` in `state` with `entries`.
    fn settings(state: &std::path::Path, entries: Value) {
        std::fs::write(state.join("settings.json"), entries.to_string()).unwrap();
    }

    /// With no `update_url` nothing is fetched and no notice shows.
    #[tokio::test]
    async fn no_update_url_fetches_nothing_and_shows_no_notice() {
        let state = tempfile::tempdir().unwrap();
        let update = Update::new(state.path().into());
        let changes = Stamper::booted();
        let mut events = changes.subscribe();
        for entries in [json!({}), json!({ "update_url": "" })] {
            settings(state.path(), entries);
            update.check(&changes).await;
            assert_eq!(
                (to_wire(update.node()), framed(&mut events)),
                (Value::Null, 0)
            );
        }
    }

    #[test]
    fn only_taji_no_update_check_1_turns_the_ask_off() {
        assert!(asks(|_| None));
        assert!(!asks(
            |name| (name == "TAJI_NO_UPDATE_CHECK").then(|| "1".into())
        ));
        for other in ["0", "", "true", "yes"] {
            assert!(asks(|_| Some(other.into())), "{other:?}");
        }
    }

    /// A site on a port the OS picks, answering each connection with the next
    /// of `answers` (the status line's code and words, then the body) and
    /// closing, then gone; each head the kernel sent, one line each, lands in
    /// `heard`.
    fn site(answers: Vec<(&'static str, String)>) -> (String, Arc<Mutex<Vec<Vec<String>>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("its port").port();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let heads = heard.clone();
        std::thread::spawn(move || {
            for (status, body) in answers {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                let mut reader = BufReader::new(&stream);
                let (mut line, mut head) = (String::new(), Vec::new());
                while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
                    head.push(line.trim_end().to_string());
                    line.clear();
                }
                heads.lock().expect("heard").push(head);
                let _ = (&stream).write_all(
                    format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });
        (format!("http://127.0.0.1:{port}/version.json"), heard)
    }

    /// How many frames went out since the last look, each `changed update`.
    fn framed(events: &mut tokio::sync::broadcast::Receiver<Stamped>) -> usize {
        let heard: Vec<ModelEvent> =
            std::iter::from_fn(|| events.try_recv().ok().map(|Stamped(_, event)| event)).collect();
        let update = ModelEvent::Changed {
            path: "update".into(),
        };
        assert!(heard.iter().all(|event| *event == update), "{heard:?}");
        heard.len()
    }

    /// The fetch through its seam, the URL: each answer settles the node, and
    /// a frame goes out only when the node moved.
    #[tokio::test]
    async fn each_answer_settles_the_node_and_frames_update_when_it_moves() {
        let own = numbers(crate::VERSION).expect("this kernel's version is x.y.z");
        let next = format!("{}.{}.{}", own[0], own[1], own[2] + 1);
        let named = |version: &str| json!({ "version": version }).to_string();
        let (url, heard) = site(vec![
            ("200 OK", named(&next)),
            ("200 OK", named(&next)),
            ("404 Not Found", "not found".into()),
            ("200 OK", named(crate::VERSION)),
            ("200 OK", "<html>".into()),
            ("200 OK", named(&next)),
            ("200 OK", json!({ "version": 2 }).to_string()),
        ]);
        let state = tempfile::tempdir().unwrap();
        settings(state.path(), json!({ "update_url": url }));
        let update = Update::new(state.path().into());
        let changes = Stamper::booted();
        let mut events = changes.subscribe();
        let newer = json!({ "version": next });

        update.check(&changes).await;
        assert_eq!(
            (to_wire(update.node()), framed(&mut events)),
            (newer.clone(), 1)
        );
        update.check(&changes).await;
        assert_eq!(
            (to_wire(update.node()), framed(&mut events)),
            (newer.clone(), 0),
            "the same answer again moved nothing"
        );
        update.check(&changes).await;
        assert_eq!(
            (to_wire(update.node()), framed(&mut events)),
            (newer.clone(), 0),
            "a 404 is no answer: the last one holds"
        );
        update.check(&changes).await;
        assert_eq!(
            (to_wire(update.node()), framed(&mut events)),
            (Value::Null, 1),
            "this kernel's own version is not newer"
        );
        update.check(&changes).await;
        assert_eq!(
            (to_wire(update.node()), framed(&mut events)),
            (Value::Null, 0),
            "a body that names no version is not newer"
        );
        update.check(&changes).await;
        assert_eq!((to_wire(update.node()), framed(&mut events)), (newer, 1));
        update.check(&changes).await;
        assert_eq!(
            (to_wire(update.node()), framed(&mut events)),
            (Value::Null, 1)
        );
        // The site is gone: no answer, and the node holds.
        update.check(&changes).await;
        assert_eq!(
            (to_wire(update.node()), framed(&mut events)),
            (Value::Null, 0)
        );

        // A bare GET each time: the head names this build and nothing of the user or this machine.
        let heard = heard.lock().expect("heard");
        assert_eq!(heard.len(), 7, "{heard:?}");
        for head in heard.iter() {
            assert_eq!(head[0], "GET /version.json HTTP/1.1");
            for line in &head[1..] {
                let (name, value) = line.split_once(':').unwrap_or_default();
                let (name, value) = (name.to_ascii_lowercase(), value.trim());
                match name.as_str() {
                    "user-agent" => assert_eq!(value, format!("taji/{}", crate::VERSION)),
                    "accept" => assert_eq!(value, "application/vnd.github+json"),
                    "host" | "accept-encoding" => {}
                    _ => panic!("{line}"),
                }
            }
        }
    }

    /// GitHub's latest-release answer names its version as `tag_name`, `v` first.
    #[tokio::test]
    async fn a_github_tag_name_is_the_version() {
        let own = numbers(crate::VERSION).expect("this kernel's version is x.y.z");
        let next = format!("{}.{}.{}", own[0], own[1], own[2] + 1);
        let (url, _) = site(vec![(
            "200 OK",
            json!({ "tag_name": format!("v{next}") }).to_string(),
        )]);
        let state = tempfile::tempdir().unwrap();
        settings(state.path(), json!({ "update_url": url }));
        let update = Update::new(state.path().into());
        update.check(&Stamper::booted()).await;
        assert_eq!(to_wire(update.node()), json!({ "version": next }));
    }

    #[test]
    fn the_page_is_the_setting_else_the_build_and_empty_is_none() {
        let state = tempfile::tempdir().unwrap();
        let build = Some("https://api.example/latest");
        assert_eq!(page(state.path(), None), None, "a source build, no setting");
        assert_eq!(page(state.path(), build).as_deref(), build);
        settings(state.path(), json!({ "update_url": "" }));
        assert_eq!(
            page(state.path(), build),
            None,
            "the empty setting beats the build"
        );
        settings(state.path(), json!({ "update_url": "https://s.example/v" }));
        assert_eq!(
            page(state.path(), build).as_deref(),
            Some("https://s.example/v")
        );
    }
}
