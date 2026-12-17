//! A messaging channel's arm ([`Channel`]): the kernel links it, sends the
//! owner's notifications through it and hears the owner on it. Registered by
//! [`crate::Build::channel`]; the kernel seals its fields and hands them by value.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::async_trait;
use crate::report::{Failed, Report};

/// A messaging platform the owner is reached on.
#[async_trait]
pub trait Channel: Send + Sync + 'static {
    /// The wire word, "discord"; `name` is "Discord".
    fn id(&self) -> &'static str;
    /// The platform's display name, "Discord".
    fn name(&self) -> &'static str;
    /// The link's secret fields.
    fn fields(&self) -> &'static [&'static str];
    /// What the platform can do.
    fn caps(&self) -> Caps;
    /// Proves `secret` against the platform or the OS: what to seal, who the owner is, what the user does next.
    /// `report` hears where the link stands as it goes: the step it waits on, each QR the user must scan and a code
    /// to type instead, newest replacing the last; an arm with none never calls it. `secret` also holds each of the
    /// form's optional `on` fields the user typed; `Linked.secret` returns none of them.
    async fn link(&self, secret: Secret, report: &Report) -> Result<Linked, Failed>;
    /// What the platform reads in `Outbound.text`; the kernel renders its Markdown into it before cutting.
    fn markup(&self) -> Markup {
        Markup::Markdown
    }
    /// One message to `owner` ("" for an out-only arm); the platform's id of what was sent.
    async fn send(&self, secret: &Secret, owner: &str, msg: &Outbound) -> Result<String, Failed>;
    /// `frame` drawn as one message with a button per reply; `text` says the same for an arm that draws none. No image.
    async fn send_framed(
        &self,
        secret: &Secret,
        owner: &str,
        text: &str,
        _frame: &Frame,
    ) -> Result<String, Failed> {
        self.send(
            secret,
            owner,
            &Outbound {
                text: text.to_string(),
                image: None,
            },
        )
        .await
    }
    /// Shows `owner` that a reply is coming, for a few seconds or until the next send; nothing where the platform
    /// has no such signal.
    async fn typing(&self, _secret: &Secret, _owner: &str) -> Result<(), Failed> {
        Ok(())
    }
    /// Its inbound transport until it breaks or its future is dropped (a child process dies with it). Only messages
    /// whose sender the platform authenticated, on the arm's own connection or under the user's own secret, reach
    /// `inbox`; its own sends never. Never called when `caps().inbound` is false.
    async fn run(&self, secret: Secret, inbox: Inbox) -> Failed;
    /// Ends the platform's side of the link (a linked-devices entry, a session on disk); called on each unlink once
    /// `run`'s future is dropped, also for a channel never linked. Nothing for an arm whose link keeps no session.
    async fn unlink(&self) -> Result<(), Failed> {
        Ok(())
    }
}

/// A link's secret fields by name. It reads and writes as the map it holds; its `Debug` names the keys and prints no
/// value, so a logged [`Linked`] leaks no token.
#[derive(Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Secret(BTreeMap<String, String>);

impl Secret {
    /// No fields.
    pub fn new() -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        struct Redacted;
        impl std::fmt::Debug for Redacted {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("<redacted>")
            }
        }
        f.debug_map()
            .entries(self.0.keys().map(|key| (key, Redacted)))
            .finish()
    }
}

impl std::ops::Deref for Secret {
    type Target = BTreeMap<String, String>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for Secret {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl From<BTreeMap<String, String>> for Secret {
    fn from(map: BTreeMap<String, String>) -> Self {
        Self(map)
    }
}

impl<const N: usize> From<[(String, String); N]> for Secret {
    fn from(fields: [(String, String); N]) -> Self {
        Self(fields.into())
    }
}

impl FromIterator<(String, String)> for Secret {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(fields: I) -> Self {
        Self(fields.into_iter().collect())
    }
}

impl IntoIterator for Secret {
    type Item = (String, String);
    type IntoIter = std::collections::btree_map::IntoIter<String, String>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl<'a> IntoIterator for &'a Secret {
    type Item = (&'a String, &'a String);
    type IntoIter = std::collections::btree_map::Iter<'a, String, String>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

/// What an arm's platform supports.
#[derive(Debug, Clone, Copy)]
pub struct Caps {
    /// Whether the platform delivers the owner's messages; `run` is called only when it does.
    pub inbound: bool,
    /// Whether a message can carry an image.
    pub images: bool,
    /// The most characters one message carries.
    pub text_limit: usize,
}

/// `owner` some where the linked account is the owner's own (iMessage); none where an inbound channel's owner pairs by code.
#[derive(Debug, Clone)]
pub struct Linked {
    /// The fields to seal: those `Channel::fields` names, with no optional `on` field.
    pub secret: Secret,
    /// The owner's id on the platform, where the link learns it.
    pub owner: Option<String>,
}

/// What a platform reads; the kernel renders its Markdown into it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Markup {
    /// Markdown as the kernel writes it.
    Markdown,
    /// Discord's Markdown.
    Discord,
    /// No formatting.
    Plain,
}

/// A message drawn as a title, a body and a button per reply; title and body are in the arm's markup.
#[derive(Debug, Clone)]
pub struct Frame {
    /// The heading, in the arm's markup.
    pub title: String,
    /// The text under the heading, in the arm's markup.
    pub body: String,
    /// One button per reply.
    pub replies: Vec<Reply>,
}

/// One button of a [`Frame`].
#[derive(Debug, Clone)]
pub struct Reply {
    /// The button's words.
    pub label: String,
    /// What a tap sends as the presser's inbound.
    pub text: String,
    /// How the button reads.
    pub tone: Tone,
}

/// How a [`Reply`]'s button reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// An approval.
    Yes,
    /// Neither.
    Plain,
    /// A refusal.
    No,
}

/// A message to send.
#[derive(Debug, Clone)]
pub struct Outbound {
    /// In the arm's `markup`, at most `text_limit` characters.
    pub text: String,
    /// A PNG.
    pub image: Option<Vec<u8>>,
}

/// A message the owner sent, its sender authenticated by the platform.
#[derive(Debug, Clone)]
pub struct Inbound {
    /// The platform's id of the message.
    pub id: String,
    /// The platform's id of its sender.
    pub sender: String,
    /// When it was sent, in Unix seconds.
    pub at_utc: i64,
    /// What it says.
    pub text: String,
}

/// Where an arm's `run` hands each authenticated inbound.
pub struct Inbox {
    heard: Box<dyn Fn(Inbound) + Send + Sync>,
}

impl Inbox {
    /// An inbox that calls `heard` for each inbound.
    pub fn new(heard: impl Fn(Inbound) + Send + Sync + 'static) -> Self {
        Self {
            heard: Box::new(heard),
        }
    }

    /// Hands `inbound` to the kernel.
    pub fn heard(&self, inbound: Inbound) {
        (self.heard)(inbound);
    }
}

/// An arm's 429 hold, as `Budget::hold` is a provider's: a 429 is never resent, and its `Retry-After` refuses every
/// later call unsent until it passes. Nothing waits on it, so a held send answers at once and the kernel decides.
#[derive(Default)]
pub struct Hold(Mutex<Option<Instant>>);

impl Hold {
    /// `Failed::Unreached` naming `platform` and the seconds left while held.
    pub fn check(&self, platform: &str) -> Result<(), Failed> {
        self.check_at(platform, Instant::now())
    }

    fn check_at(&self, platform: &str, now: Instant) -> Result<(), Failed> {
        let left = self.until().map(|at| at.saturating_duration_since(now));
        match left.filter(|left| !left.is_zero()) {
            Some(left) => Err(Failed::Unreached(format!(
                "{platform} asked Taji to slow down; it sends again in {} s.",
                left.as_secs_f64().ceil()
            ))),
            None => Ok(()),
        }
    }

    /// A 429's `Failed::Unreached`, `why` then the wait: held for `retry_after`, the header's value in seconds (a
    /// fraction allowed), only ever extended. A value that names no seconds holds nothing, and the error says so.
    pub fn limited(&self, why: &str, retry_after: Option<&str>) -> Failed {
        self.limited_at(why, retry_after, Instant::now())
    }

    fn limited_at(&self, why: &str, retry_after: Option<&str>, now: Instant) -> Failed {
        let wait = retry_after
            .and_then(|v| v.trim().parse().ok())
            .and_then(|secs| Duration::try_from_secs_f64(secs).ok());
        let Some(wait) = wait else {
            return Failed::Unreached(format!("{why} It named no wait."));
        };
        let at = now + wait;
        let mut until = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        *until = Some(until.map_or(at, |held| held.max(at)));
        Failed::Unreached(format!(
            "{why} Taji waits {} s before its next request.",
            wait.as_secs_f64().ceil()
        ))
    }

    fn until(&self) -> Option<Instant> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(failed: Failed) -> String {
        match failed {
            Failed::Unreached(why) => why,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_429_holds_every_call_until_its_retry_after_and_only_extends() {
        let hold = Hold::default();
        let now = Instant::now();
        assert!(hold.check_at("Chat", now).is_ok());
        let why = said(hold.limited_at("Chat answered 429.", Some("1.5"), now));
        assert_eq!(
            why,
            "Chat answered 429. Taji waits 2 s before its next request."
        );
        let refused = said(hold.check_at("Chat", now).unwrap_err());
        assert_eq!(
            refused,
            "Chat asked Taji to slow down; it sends again in 2 s."
        );
        let held = hold.until().unwrap();
        said(hold.limited_at("Chat answered 429.", Some("0"), now));
        assert_eq!(
            hold.until(),
            Some(held),
            "a shorter wait never shortens a hold"
        );
        assert!(
            hold.check_at("Chat", now + Duration::from_millis(1499))
                .is_err()
        );
        assert!(
            hold.check_at("Chat", now + Duration::from_millis(1500))
                .is_ok()
        );
    }

    #[test]
    fn a_429_naming_no_seconds_holds_nothing() {
        let hold = Hold::default();
        for value in [None, Some("Wed, 21 Oct 2026 07:28:00 GMT"), Some("-1")] {
            let why = said(hold.limited("Chat answered 429.", value));
            assert_eq!(why, "Chat answered 429. It named no wait.", "{value:?}");
            assert!(hold.check("Chat").is_ok(), "{value:?}");
        }
    }

    #[test]
    fn a_linked_prints_its_secret_keys_never_their_values() {
        let secret: Secret = [("token".to_string(), "hunter2".to_string())]
            .into_iter()
            .collect();
        let linked = Linked {
            secret,
            owner: None,
        };
        let shown = format!("{linked:?}");
        assert!(!shown.contains("hunter2"), "{shown}");
        assert!(shown.contains("token"), "{shown}");
    }
}
