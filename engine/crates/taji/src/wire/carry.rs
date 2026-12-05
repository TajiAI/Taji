//! What a guided flow holds between reads. Secret fields an agent carries stay in memory for the run
//! alone: never written to disk, served, or logged. A mark, the `do` step a flow last passed, is kept in
//! `<state dir>/flows.json`: a position, not a fact. A hand-off (`flow` to `(session, needs_you)`) stays
//! in memory too, framed `changed flows` as its chat moves, its flag flips or `flow/pass` moves it to
//! another flow, and dropped when its chat closes or a read finds its flow done.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::Value;
use taji_trading::ModelEvent;
use tokio::sync::broadcast;

use super::ws::Stamper;
use crate::entitlements::forms::Form;
use crate::plugin::Registry;

const MARKS: &str = "flows.json";

pub struct Carry {
    held: Mutex<BTreeMap<String, BTreeMap<String, String>>>,
    /// Each flow's `(step, at_utc)`, the file's rows.
    marks: Mutex<BTreeMap<String, (String, i64)>>,
    /// Each flow's handed-off chat session and whether it waits on the user's own hand, memory only.
    hands: Arc<Mutex<BTreeMap<String, (String, bool)>>>,
    state: PathBuf,
    plugins: Arc<Registry>,
    changes: Stamper,
}

impl Carry {
    #[must_use]
    pub fn new(plugins: Arc<Registry>, changes: Stamper, state: PathBuf) -> Self {
        let marks = std::fs::read(state.join(MARKS))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|file| {
                Some(
                    (file.as_object()?.iter())
                        .filter_map(|(flow, row)| {
                            Some((
                                flow.clone(),
                                (row["step"].as_str()?.to_string(), row["at_utc"].as_i64()?),
                            ))
                        })
                        .collect(),
                )
            })
            .unwrap_or_default();
        Self {
            held: Mutex::new(BTreeMap::new()),
            marks: Mutex::new(marks),
            hands: Arc::default(),
            state,
            plugins,
            changes,
        }
    }

    /// Every flow's mark `(step, at_utc)`.
    #[must_use]
    pub fn marks(&self) -> BTreeMap<String, (String, i64)> {
        self.marks.lock().expect("marks lock poisoned").clone()
    }

    /// The chat `flow/hand` started for `flow`: kept, framed `changed flows`, and followed until it closes.
    pub fn hand(&self, flow: &str, session: &str, frames: broadcast::Receiver<String>) {
        self.hands
            .lock()
            .expect("hands lock poisoned")
            .insert(flow.to_string(), (session.to_string(), false));
        stamp_flows(&self.changes);
        let hands = Arc::clone(&self.hands);
        let changes = self.changes.clone();
        let session = session.to_string();
        std::thread::spawn(move || follow_hand(&hands, &changes, &session, frames));
    }

    /// Moves `from`'s hand-off onto `to`, its need cleared, and frames `changed flows`; `false` with none on `from`.
    pub fn pass(&self, from: &str, to: &str) -> bool {
        {
            let mut hands = self.hands.lock().expect("hands lock poisoned");
            let Some((session, _)) = hands.remove(from) else {
                return false;
            };
            hands.insert(to.to_string(), (session, false));
        }
        stamp_flows(&self.changes);
        true
    }

    /// Drops `flow`'s hand-off and answers the session it held, `None` with none; framed
    /// `changed flows` and `changed agent`, since the hand leaves both reads. Its mark stays.
    pub fn take(&self, flow: &str) -> Option<String> {
        let (session, _) = self
            .hands
            .lock()
            .expect("hands lock poisoned")
            .remove(flow)?;
        stamp_flows(&self.changes);
        self.changes.send(ModelEvent::Changed {
            path: "agent".into(),
        });
        Some(session)
    }

    /// The session handed `flow` and whether it waits on the user's own hand, while its chat has not closed.
    #[must_use]
    pub fn handed(&self, flow: &str) -> Option<(String, bool)> {
        self.hands
            .lock()
            .expect("hands lock poisoned")
            .get(flow)
            .cloned()
    }

    /// The flow whose hand-off holds `session`, the inverse of [`Carry::handed`].
    #[must_use]
    pub fn flow_of(&self, session: &str) -> Option<String> {
        self.hands
            .lock()
            .expect("hands lock poisoned")
            .iter()
            .find(|(_, (held, _))| held == session)
            .map(|(flow, _)| flow.clone())
    }

    /// Sets whether the hand-off on `flow` waits on the user's own hand; the flag as it then stands, `false` with no hand-off.
    pub fn need(&self, flow: &str, on: bool) -> bool {
        let changed = {
            let mut hands = self.hands.lock().expect("hands lock poisoned");
            let Some((_, needs)) = hands.get_mut(flow) else {
                return false;
            };
            let changed = *needs != on;
            *needs = on;
            changed
        };
        if changed {
            stamp_flows(&self.changes);
        }
        on
    }

    /// Ends the hand-off of every flow the read `flows` finds done, so a later unlink never brings its chat back as its hand.
    pub fn unhand_done(&self, flows: &Value) {
        let mut hands = self.hands.lock().expect("hands lock poisoned");
        hands.retain(|flow, _| flows[flow.as_str()]["done"] != true);
    }

    /// Marks `flow` at `step` as of now, or clears its mark when `step` is `None`, and frames `changed flows`.
    ///
    /// # Errors
    /// The write of `flows.json`; the mark then stands as it was.
    pub fn mark(&self, flow: &str, step: Option<&str>) -> std::io::Result<()> {
        let mut marks = self.marks.lock().expect("marks lock poisoned");
        let mut next = marks.clone();
        match step {
            Some(step) => {
                let at = chrono::Utc::now().timestamp();
                next.insert(flow.to_string(), (step.to_string(), at));
            }
            None => {
                next.remove(flow);
            }
        }
        let file: serde_json::Map<String, Value> = (next.iter())
            .map(|(flow, (step, at))| {
                (
                    flow.clone(),
                    serde_json::json!({ "step": step, "at_utc": at }),
                )
            })
            .collect();
        super::owner_only(&self.state.join(MARKS), &Value::Object(file).to_string())?;
        *marks = next;
        drop(marks);
        if let Some((_, needs)) = self
            .hands
            .lock()
            .expect("hands lock poisoned")
            .get_mut(flow)
        {
            *needs = false;
        }
        self.changes.send(ModelEvent::Changed {
            path: "flows".into(),
        });
        Ok(())
    }

    /// Sets `field` on `flow` when `value` is `Some`, or drops it when `None`.
    /// Returns the names then held for `flow` in the form's `fields` order,
    /// framing `changed flows` only when that set of names changes.
    pub fn carry(&self, flow: &str, field: &str, value: Option<String>) -> Vec<String> {
        let (changed, names) = {
            let mut held = self.held.lock().expect("carry lock poisoned");
            let changed = match value {
                Some(v) => held
                    .entry(flow.to_string())
                    .or_default()
                    .insert(field.to_string(), v)
                    .is_none(),
                None => {
                    let removed = held
                        .get_mut(flow)
                        .is_some_and(|fields| fields.remove(field).is_some());
                    if held.get(flow).is_some_and(BTreeMap::is_empty) {
                        held.remove(flow);
                    }
                    removed
                }
            };
            let names = held
                .get(flow)
                .map(|m| self.ordered_names(flow, m))
                .unwrap_or_default();
            (changed, names)
        };
        if changed {
            self.changes.send(ModelEvent::Changed {
                path: "flows".into(),
            });
        }
        names
    }

    /// Whether any flow holds a field: the wire asks before it builds the forms on a post.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.held.lock().expect("carry lock poisoned").is_empty()
    }

    /// Carried field names currently held for `flow`, in the form's `fields` order.
    #[must_use]
    pub fn names(&self, flow: &str) -> Vec<String> {
        let held = self.held.lock().expect("carry lock poisoned");
        held.get(flow)
            .map(|m| self.ordered_names(flow, m))
            .unwrap_or_default()
    }

    /// Finds the form whose `post.route` is `target` and whose `post.body`
    /// entries all equal `body`'s; if its flow holds anything, takes its
    /// fields whole and answers `body` with each carried value written where
    /// `body` lacks that key or holds an empty string; else `None`.
    #[must_use]
    pub fn fill(&self, forms: &[Form], target: &str, body: &[u8]) -> Option<Vec<u8>> {
        let Ok(Value::Object(mut map)) = serde_json::from_slice::<Value>(body) else {
            return None;
        };
        let form = forms.iter().find(|form| {
            let Some(post) = form.post.as_ref() else {
                return false;
            };
            if post.route != target {
                return false;
            }
            let Ok(Value::Object(fixed)) = serde_json::to_value(&post.body) else {
                return false;
            };
            fixed.iter().all(|(k, v)| map.get(k) == Some(v))
        })?;
        let taken = {
            let mut held = self.held.lock().expect("carry lock poisoned");
            held.remove(&form.decl.form)
        };
        let fields = taken.filter(|m| !m.is_empty())?;
        self.changes.send(ModelEvent::Changed {
            path: "flows".into(),
        });
        for (k, v) in fields {
            let fill = match map.get(&k) {
                None => true,
                Some(Value::String(s)) => s.is_empty(),
                Some(_) => false,
            };
            if fill {
                map.insert(k, Value::String(v));
            }
        }
        serde_json::to_vec(&Value::Object(map)).ok()
    }

    fn ordered_names(&self, flow: &str, map: &BTreeMap<String, String>) -> Vec<String> {
        if map.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(map.len());
        if let Some(decl) = self
            .plugins
            .enabled_manifests()
            .into_iter()
            .flat_map(|m| m.link)
            .find(|d| d.form == flow)
        {
            for field in &decl.fields {
                if map.contains_key(&field.name) {
                    out.push(field.name.clone());
                }
            }
        }
        for name in map.keys() {
            if !out.contains(name) {
                out.push(name.clone());
            }
        }
        out
    }
}

fn stamp_flows(changes: &Stamper) {
    changes.send(ModelEvent::Changed {
        path: "flows".into(),
    });
}

/// Follows `session`'s chat under whichever flow holds it now, so a hand-off `flow/pass` moved still ends.
fn follow_hand(
    hands: &Mutex<BTreeMap<String, (String, bool)>>,
    changes: &Stamper,
    session: &str,
    mut frames: broadcast::Receiver<String>,
) {
    loop {
        let frame = match frames.blocking_recv() {
            Ok(frame) => frame,
            Err(broadcast::error::RecvError::Lagged(_)) => {
                stamp_flows(changes);
                continue;
            }
            Err(broadcast::error::RecvError::Closed) => break,
        };
        let event = frame
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("event: "))
            .unwrap_or_default();
        match event {
            "prompt" | "done" | "error" => {
                let mut held = hands.lock().expect("hands lock poisoned");
                if let Some((_, needs)) = held.values_mut().find(|(s, _)| s == session) {
                    *needs = false;
                }
                drop(held);
                stamp_flows(changes);
            }
            "permission" | "question" | "answered" => {
                stamp_flows(changes);
            }
            "closed" => break,
            _ => {}
        }
    }
    let mut held = hands.lock().expect("hands lock poisoned");
    let before = held.len();
    held.retain(|_, (s, _)| s != session);
    let ended = held.len() < before;
    drop(held);
    if ended {
        stamp_flows(changes);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use taji_plugin::{Build, Manifest, Plugin};
    use taji_trading::ModelEvent;

    use super::*;
    use crate::entitlements::forms::{Form, Post, PostBody};
    use crate::wire::ws::Stamped;

    struct TwoFieldPlugin;
    impl Plugin for TwoFieldPlugin {
        fn manifest(&self) -> Manifest {
            Manifest::parse(
                r#"id = "discord"
name = "Discord"
version = "0.1.0"
[[link]]
form = "discord"
kind = "fields"
group = "Channels"
title = "Discord"
lede = "Lede."
next = "Token"
risk = "Risk."
act = "Link"
brief = { why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }
fields = [
  { name = "token", label = "Bot token", kind = "secret" },
  { name = "alpha", label = "Alpha", kind = "secret" },
]
"#,
            )
        }
        fn build(&self, _: &mut Build) {}
    }

    fn registry() -> Arc<Registry> {
        let (wake, _) = crate::data::wake_lanes();
        let mut reg = Registry::new(&wake);
        reg.add(Arc::new(TwoFieldPlugin), &wake, None);
        Arc::new(reg)
    }

    fn form(id: &str, route: &str, channel: &str) -> Form {
        let decl = Manifest::parse(&format!(
            r#"id = "{id}"
name = "{id}"
version = "0.1.0"
[[link]]
form = "{id}"
kind = "fields"
group = "Channels"
title = "{id}"
lede = "Lede."
next = "Next"
risk = "Risk."
act = "Link"
brief = {{ why = "Why.", reads = "Reads.", never = "Never.", need = "Need." }}
fields = [{{ name = "token", label = "Token", kind = "secret" }}]
"#
        ))
        .link
        .into_iter()
        .next()
        .unwrap();
        Form {
            plugin: id.into(),
            decl,
            post: Some(Post {
                route: route.into(),
                body: PostBody {
                    channel: Some(channel.into()),
                    ..PostBody::default()
                },
            }),
            again: None,
            record: None,
            handoff: false,
            opens: Vec::new(),
        }
    }

    #[test]
    fn carried_field_fills_an_empty_body() {
        let carry = Carry::new(registry(), Stamper::booted(), PathBuf::new());
        let forms = [form("discord", "channels/link", "discord")];
        assert_eq!(
            carry.carry("discord", "token", Some("bot-secret".into())),
            vec!["token"]
        );
        let filled = carry
            .fill(&forms, "channels/link", br#"{"channel":"discord"}"#)
            .expect("filled body");
        let parsed: Value = serde_json::from_slice(&filled).unwrap();
        assert_eq!(
            parsed,
            json!({ "channel": "discord", "token": "bot-secret" })
        );
        assert!(carry.names("discord").is_empty());

        // An explicit empty string is also filled.
        carry.carry("discord", "token", Some("bot-secret-2".into()));
        let filled = carry
            .fill(
                &forms,
                "channels/link",
                br#"{"channel":"discord","token":""}"#,
            )
            .expect("filled body for empty string");
        let parsed: Value = serde_json::from_slice(&filled).unwrap();
        assert_eq!(
            parsed,
            json!({ "channel": "discord", "token": "bot-secret-2" })
        );
    }

    #[test]
    fn typed_field_wins_over_carried() {
        let carry = Carry::new(registry(), Stamper::booted(), PathBuf::new());
        let forms = [form("discord", "channels/link", "discord")];
        carry.carry("discord", "token", Some("carried-secret".into()));
        let filled = carry
            .fill(
                &forms,
                "channels/link",
                br#"{"channel":"discord","token":"typed-secret"}"#,
            )
            .expect("filled returns Some while flow held fields");
        let parsed: Value = serde_json::from_slice(&filled).unwrap();
        assert_eq!(
            parsed,
            json!({ "channel": "discord", "token": "typed-secret" })
        );
        assert!(carry.names("discord").is_empty());
    }

    #[test]
    fn any_post_of_its_form_empties_the_flow() {
        let carry = Carry::new(registry(), Stamper::booted(), PathBuf::new());
        let forms = [form("discord", "channels/link", "discord")];
        carry.carry("discord", "token", Some("secret".into()));
        assert!(
            carry
                .fill(&forms, "channels/link", br#"{"channel":"discord"}"#)
                .is_some()
        );
        assert!(carry.names("discord").is_empty());
        // A second post sees an empty flow and answers None.
        assert!(
            carry
                .fill(&forms, "channels/link", br#"{"channel":"discord"}"#)
                .is_none()
        );
    }

    #[test]
    fn post_of_another_form_takes_nothing() {
        let carry = Carry::new(registry(), Stamper::booted(), PathBuf::new());
        let forms = [
            form("discord", "channels/link", "discord"),
            form("slack", "channels/link", "slack"),
        ];
        carry.carry("discord", "token", Some("secret".into()));
        assert!(
            carry
                .fill(&forms, "channels/link", br#"{"channel":"slack"}"#)
                .is_none()
        );
        assert!(
            carry
                .fill(&forms, "link/data/link", br#"{"channel":"discord"}"#)
                .is_none()
        );
        assert_eq!(carry.names("discord"), vec!["token"]);
    }

    #[test]
    fn fill_answers_none_while_empty() {
        let carry = Carry::new(registry(), Stamper::booted(), PathBuf::new());
        let forms = [form("discord", "channels/link", "discord")];
        assert!(
            carry
                .fill(&forms, "channels/link", br#"{"channel":"discord"}"#)
                .is_none()
        );
    }

    #[test]
    fn names_follow_fields_order_and_frame_only_when_set_changes() {
        let changes = Stamper::booted();
        let mut feed = changes.subscribe();
        let carry = Carry::new(registry(), changes, PathBuf::new());

        // Dropping an absent field frames nothing.
        assert!(carry.carry("discord", "token", None).is_empty());
        assert!(feed.try_recv().is_err());

        // Add `alpha` first, then `token`: `fields` declares `token` before `alpha`.
        assert_eq!(
            carry.carry("discord", "alpha", Some("a".into())),
            vec!["alpha"]
        );
        assert!(matches!(
            feed.try_recv(),
            Ok(Stamped(_, ModelEvent::Changed { path })) if path == "flows"
        ));
        assert_eq!(
            carry.carry("discord", "token", Some("t".into())),
            vec!["token", "alpha"]
        );
        assert!(matches!(
            feed.try_recv(),
            Ok(Stamped(_, ModelEvent::Changed { path })) if path == "flows"
        ));
        assert_eq!(carry.names("discord"), vec!["token", "alpha"]);

        // Replacing an existing field's value frames nothing.
        assert_eq!(
            carry.carry("discord", "token", Some("t2".into())),
            vec!["token", "alpha"]
        );
        assert!(feed.try_recv().is_err());

        // Dropping a held field frames `changed flows`.
        assert_eq!(carry.carry("discord", "token", None), vec!["alpha"]);
        assert!(matches!(
            feed.try_recv(),
            Ok(Stamped(_, ModelEvent::Changed { path })) if path == "flows"
        ));
    }

    #[test]
    fn a_mark_is_kept_in_flows_json_across_a_relaunch_and_frames_flows() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Stamper::booted();
        let mut feed = changes.subscribe();
        let carry = Carry::new(registry(), changes.clone(), dir.path().into());
        assert!(carry.marks().is_empty());
        carry.mark("discord", Some("app")).unwrap();
        assert!(matches!(
            feed.try_recv(),
            Ok(Stamped(_, ModelEvent::Changed { path })) if path == "flows"
        ));
        let (step, at) = carry.marks()["discord"].clone();
        assert_eq!(step, "app");
        let file: Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("flows.json")).unwrap()).unwrap();
        assert_eq!(file, json!({ "discord": { "step": "app", "at_utc": at } }));

        let again = Carry::new(registry(), changes, dir.path().into());
        assert_eq!(again.marks()["discord"], ("app".to_string(), at));
        again.mark("discord", None).unwrap();
        assert!(again.marks().is_empty());
        let file: Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("flows.json")).unwrap()).unwrap();
        assert_eq!(file, json!({}));
    }

    #[test]
    fn a_mark_that_cannot_be_written_stands_as_it_was() {
        let carry = Carry::new(
            registry(),
            Stamper::booted(),
            PathBuf::from("/nonexistent/taji-marks"),
        );
        assert!(carry.mark("discord", Some("app")).is_err());
        assert!(carry.marks().is_empty());
    }

    fn next_flows(feed: &mut tokio::sync::broadcast::Receiver<Stamped>) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            match feed.try_recv() {
                Ok(Stamped(_, ModelEvent::Changed { path })) => {
                    assert_eq!(path, "flows");
                    return;
                }
                Ok(other) => panic!("unexpected event: {other:?}"),
                Err(tokio::sync::broadcast::error::TryRecvError::Empty) => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "timed out waiting for changed flows"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                Err(e) => panic!("feed error: {e:?}"),
            }
        }
    }

    #[test]
    fn a_hand_is_kept_framed_as_its_chat_moves_and_dropped_when_it_closes() {
        let changes = Stamper::booted();
        let mut feed = changes.subscribe();
        let carry = Carry::new(registry(), changes, PathBuf::new());

        let frame = |name: &str| format!("event: {name}\ndata: {{}}\n\n");

        assert_eq!(carry.handed("discord"), None);

        let (tx1, rx1) = tokio::sync::broadcast::channel::<String>(16);
        carry.hand("discord", "s1", rx1);
        assert_eq!(carry.handed("discord"), Some(("s1".into(), false)));
        next_flows(&mut feed);

        // `update` frames nothing; `done` frames `flows`.
        tx1.send(frame("update")).unwrap();
        tx1.send(frame("done")).unwrap();
        next_flows(&mut feed);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(feed.try_recv().is_err());

        for event in ["prompt", "error", "permission", "question", "answered"] {
            tx1.send(frame(event)).unwrap();
            next_flows(&mut feed);
        }

        // Replacing the hand with `s2` keeps `s2` even when `s1` closes. Its
        // chat lags before it is followed, which a follower keeping up never
        // would: lagged frames `flows` and keeps following.
        let (tx2, rx2) = tokio::sync::broadcast::channel::<String>(4);
        for _ in 0..8 {
            tx2.send(frame("update")).unwrap();
        }
        carry.hand("discord", "s2", rx2);
        assert_eq!(carry.handed("discord"), Some(("s2".into(), false)));
        next_flows(&mut feed);
        next_flows(&mut feed);

        tx1.send(frame("closed")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(carry.handed("discord"), Some(("s2".into(), false)));
        assert!(feed.try_recv().is_err());

        // `closed` clears the entry and frames `flows`.
        tx2.send(frame("closed")).unwrap();
        next_flows(&mut feed);
        assert_eq!(carry.handed("discord"), None);

        // Dropping the sender (`RecvError::Closed`) also clears and frames `flows`.
        let (tx3, rx3) = tokio::sync::broadcast::channel::<String>(4);
        carry.hand("discord", "s3", rx3);
        assert_eq!(carry.handed("discord"), Some(("s3".into(), false)));
        next_flows(&mut feed);
        drop(tx3);
        next_flows(&mut feed);
        assert_eq!(carry.handed("discord"), None);
    }

    #[test]
    fn flow_of_names_the_flow_holding_a_chat_as_it_is_handed_passed_and_closed() {
        let carry = Carry::new(registry(), Stamper::booted(), PathBuf::new());
        assert_eq!(carry.flow_of("s1"), None);
        let (tx, rx) = tokio::sync::broadcast::channel::<String>(4);
        carry.hand("first", "s1", rx);
        assert_eq!(carry.flow_of("s1").as_deref(), Some("first"));
        assert_eq!(carry.flow_of("s2"), None);
        carry.pass("first", "discord");
        assert_eq!(carry.flow_of("s1").as_deref(), Some("discord"));
        tx.send("event: closed\ndata: {}\n\n".into()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while carry.flow_of("s1").is_some() {
            assert!(std::time::Instant::now() < deadline, "never dropped");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_take_drops_the_hand_answers_its_session_frames_flows_and_agent_and_keeps_the_mark() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Stamper::booted();
        let mut feed = changes.subscribe();
        let carry = Carry::new(registry(), changes, dir.path().into());
        assert_eq!(carry.take("discord"), None);
        assert!(feed.try_recv().is_err(), "nothing taken, nothing framed");

        carry.mark("discord", Some("app")).unwrap();
        next_flows(&mut feed);
        let (_tx, rx) = tokio::sync::broadcast::channel::<String>(4);
        carry.hand("discord", "s1", rx);
        next_flows(&mut feed);

        assert_eq!(carry.take("discord").as_deref(), Some("s1"));
        assert_eq!(carry.handed("discord"), None);
        assert_eq!(carry.flow_of("s1"), None);
        assert_eq!(carry.marks()["discord"].0, "app");
        let paths: Vec<String> = std::iter::from_fn(|| match feed.try_recv() {
            Ok(Stamped(_, ModelEvent::Changed { path })) => Some(path),
            _ => None,
        })
        .collect();
        assert_eq!(paths, ["flows", "agent"]);
        assert_eq!(carry.take("discord"), None);
    }

    #[test]
    fn a_read_that_finds_a_flow_done_ends_its_hand() {
        let carry = Carry::new(registry(), Stamper::booted(), PathBuf::new());
        let (_tx1, rx1) = tokio::sync::broadcast::channel::<String>(4);
        let (_tx2, rx2) = tokio::sync::broadcast::channel::<String>(4);
        carry.hand("discord", "s1", rx1);
        carry.hand("fred", "s2", rx2);
        carry.unhand_done(&json!({ "discord": { "done": true }, "fred": { "done": false } }));
        assert_eq!(carry.handed("discord"), None);
        assert_eq!(carry.handed("fred"), Some(("s2".into(), false)));
    }

    #[test]
    fn a_need_is_kept_on_its_hand_and_cleared_by_a_mark_a_prompt_or_the_turns_end() {
        let dir = tempfile::tempdir().unwrap();
        let changes = Stamper::booted();
        let mut feed = changes.subscribe();
        let carry = Carry::new(registry(), changes, dir.path().into());
        let frame = |name: &str| format!("event: {name}\ndata: {{}}\n\n");

        // No hand: `need` is `false` and frames nothing.
        assert!(!carry.need("discord", true));
        assert!(feed.try_recv().is_err());

        let (tx, rx) = tokio::sync::broadcast::channel::<String>(16);
        carry.hand("discord", "s1", rx);
        next_flows(&mut feed);
        assert_eq!(carry.handed("discord"), Some(("s1".into(), false)));

        // Setting `need` frames once; setting it again while already set frames nothing.
        assert!(carry.need("discord", true));
        assert_eq!(carry.handed("discord"), Some(("s1".into(), true)));
        next_flows(&mut feed);
        assert!(carry.need("discord", true));
        assert!(feed.try_recv().is_err());

        // `update` keeps it.
        tx.send(frame("update")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(carry.handed("discord"), Some(("s1".into(), true)));
        assert!(feed.try_recv().is_err());

        // `done`, `prompt`, and `error` each clear it and frame `flows`.
        for event in ["done", "prompt", "error"] {
            if carry.handed("discord").is_some_and(|(_, n)| !n) {
                assert!(carry.need("discord", true));
                next_flows(&mut feed);
            }
            tx.send(frame(event)).unwrap();
            next_flows(&mut feed);
            assert_eq!(
                carry.handed("discord"),
                Some(("s1".into(), false)),
                "{event}"
            );
        }

        // `mark` clears it (and frames `flows`).
        assert!(carry.need("discord", true));
        next_flows(&mut feed);
        carry.mark("discord", Some("app")).unwrap();
        next_flows(&mut feed);
        assert_eq!(carry.handed("discord"), Some(("s1".into(), false)));

        // Clearing `need` directly frames once.
        assert!(carry.need("discord", true));
        next_flows(&mut feed);
        assert!(!carry.need("discord", false));
        next_flows(&mut feed);
        assert_eq!(carry.handed("discord"), Some(("s1".into(), false)));
        assert!(!carry.need("discord", false));
        assert!(feed.try_recv().is_err());
    }

    #[test]
    fn a_pass_moves_the_hand_clears_its_need_and_ends_on_the_passed_flow_when_its_chat_closes() {
        let changes = Stamper::booted();
        let mut feed = changes.subscribe();
        let carry = Carry::new(registry(), changes, PathBuf::new());

        // No hand-off on `first`: `false`, nothing framed.
        assert!(!carry.pass("first", "discord"));
        assert!(feed.try_recv().is_err());

        let (tx, rx) = tokio::sync::broadcast::channel::<String>(4);
        carry.hand("first", "s1", rx);
        next_flows(&mut feed);
        assert!(carry.need("first", true));
        next_flows(&mut feed);

        assert!(carry.pass("first", "discord"));
        next_flows(&mut feed);
        assert_eq!(carry.handed("first"), None);
        assert_eq!(carry.handed("discord"), Some(("s1".into(), false)));

        // The chat's turn reaches the flow it now holds.
        assert!(carry.need("discord", true));
        next_flows(&mut feed);
        tx.send("event: done\ndata: {}\n\n".into()).unwrap();
        next_flows(&mut feed);
        assert_eq!(carry.handed("discord"), Some(("s1".into(), false)));

        tx.send("event: closed\ndata: {}\n\n".into()).unwrap();
        next_flows(&mut feed);
        assert_eq!(carry.handed("discord"), None);
    }
}
