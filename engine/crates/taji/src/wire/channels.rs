//! The messaging channels ([`taji_plugin::channel::Channel`]): linked, told
//! each alert's desk note, and heard as the owner's conversation. A client of the
//! change feed, so the kernel loop never waits on a send. The owner rule
//! ([`owner_rule`]) is the one guard between a chat account and a card that
//! can run a shell.

use crate::wire::Code;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::{Value, json};
use taji_plugin::Scope;
use taji_plugin::channel::{self, Channel as Arm, Frame, Inbound, Inbox, Outbound, Secret, Tone};
use taji_plugin::report::{self, Failed, Report};
use taji_trading::ModelEvent;
use tokio::sync::broadcast::error::RecvError;

use super::capture::Capture;
use super::data::bad_ask;
use super::markup::{chunk, code, fence, render};
pub use super::sealed::{FormWords, Vault};
use super::sealed::{Sealed, takes_no, vault_locked};
use super::ws::{Stamped, Stamper};
use super::{Reply, Request, answers, in_process, now};
use crate::agent::{Now, Origin, Pick, STOPPED, Said};

/// The conversation's `ask`.
pub type Ask = Arc<dyn Fn(&str, &Origin) -> Result<mpsc::Receiver<Said>, Reply> + Send + Sync>;
/// The conversation's `fresh`, handed the adapter id a command names.
pub type Fresh = Arc<dyn Fn(Option<&str>) -> Result<Now, Reply> + Send + Sync>;
/// The app's answer to a request.
pub type Answer = Arc<dyn Fn(Request) -> Reply + Send + Sync>;

/// What `Channels` is handed besides its arms: the test's seam.
pub struct Seams {
    pub ask: Ask,
    /// `Agent::answer`, handed a card's `{session, request, option}`.
    pub pick: Arc<dyn Fn(crate::agent::CardAnswer) -> Reply + Send + Sync>,
    /// `Agent::now`.
    pub now: Arc<dyn Fn() -> Result<Now, Reply> + Send + Sync>,
    pub fresh: Fresh,
    /// The app, which the alerts read desk notes and watches through.
    pub app: Answer,
    pub vault: Vault,
}

const FILE: &str = "channels.json";
/// The letters of a pairing code and a card's token: no `l`, read as `1`.
const LETTERS: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
pub(super) const CODE_LEN: usize = 8;
const TOKEN_LEN: usize = 5;
const CODE_LIFE: Duration = Duration::from_secs(600);
const LATE_SECS: i64 = 120;
const RERUN: Duration = Duration::from_secs(5);
const DETAIL_CHARS: usize = 600;
const CARD_TITLE_CHARS: usize = 100;
const CARD_INLINE_CHARS: usize = 60;
pub(super) const CARD_BODY_CHARS: usize = 1200;
/// Inside the 10 s a platform's typing signal lasts.
const TYPING_EVERY: Duration = Duration::from_secs(8);

const LINKED: &str = "Linked to Taji.";
const LATE: &str = "Not run: Taji heard this late.";
const NO_SUCH: &str = "No such request.";
const HELP: &str = "Taji commands: `taji new` starts a new thread. `taji agent <id>` starts one on another agent; `taji agent` lists them. `taji status` says where your messages go. On that desk, `/open <pane>` opens a pane as its popup and `/split <pane>` adds one (a kind: `chart`, `chain`, `watchlist`, …), `/layout <name>` picks a layout and `/symbol <ticker>` sets the focused chart; where your app takes `/` for its own, write `taji open <pane>` and so on. `/alert` and a plugin's commands run only in Taji's window.";

struct Pairing {
    code: String,
    until: Instant,
}

/// A refusal word and the step `Said::At` last named before it failed.
pub type KeptFailure = (String, Option<String>);

/// What `GET /read/channels` answers: one row per messaging channel this build holds.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct ChannelList(pub Vec<Channel>);

/// A messaging channel.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
pub struct Channel {
    /// The wire word (`discord`), what `channels/*` verbs name it by.
    pub id: &'static str,
    /// The platform as a person writes it (`Discord`).
    pub name: &'static str,
    /// The secret fields its link takes.
    pub fields: &'static [&'static str],
    /// Whether the owner is heard on it.
    pub inbound: bool,
    pub state: ChannelState,
    /// The arm's last sentence (a run that ended, a failed send), `null` once a send lands.
    pub error: Option<String>,
    /// The pending link's QR payload when its arm has shown one, dropped when the link settles or fails.
    pub qr: Option<String>,
    /// The code the user may type on their phone instead of scanning `qr`, when its arm has shown one.
    pub code: Option<String>,
    /// The pending pairing code the owner sends the bot while `pairing` and unexpired; `null` but to the local and sheet tokens.
    pub pair: Option<String>,
    /// The bound owner's handle as the channel reports it; `null` when unbound or outside the local and sheet tokens.
    pub owner: Option<String>,
    /// UTC seconds of the last send.
    pub last_sent_utc: Option<i64>,
}

/// Where a channel's link stands: `unlinked`; `locked` (linked, its secret sealed under vault record
/// `channel_<id>` in a vault this session has not opened); `pairing` (linked, waiting on the code); `linked`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChannelState {
    Unlinked,
    Locked,
    Pairing,
    Linked,
}

#[derive(Default)]
struct Slot {
    /// In `channels.json`.
    linked: bool,
    owner: Option<String>,
    /// Held once the vault let it be read: an arm with no fields holds an empty one.
    secret: Option<Secret>,
    pairing: Option<Pairing>,
    error: Option<String>,
    qr: Option<String>,
    /// The code `Said::Code` last gave, typed on the phone instead of scanning `qr`.
    code: Option<String>,
    /// The step `Said::At` last named while `linking` is in flight.
    standing: Option<String>,
    /// A `Failed::Word` from a link, `run` or send, with the step last said, kept until a link or send lands.
    failed: Option<KeptFailure>,
    last_sent_utc: Option<i64>,
    run: Option<tokio::task::JoinHandle<()>>,
    linking: Option<tokio::task::JoinHandle<()>>,
    seen: HashSet<String>,
}

impl Slot {
    /// Drops the pending link's `qr` and `code`; whether either was held.
    fn clear_pending(&mut self) -> bool {
        let qr = self.qr.take().is_some();
        self.code.take().is_some() || qr
    }
}

/// A card relayed to a channel, under the token its reply names.
struct Card {
    channel: &'static str,
    ask: u64,
    session: String,
    request: String,
    picks: Vec<Pick>,
}

#[derive(Default)]
struct Held {
    slots: HashMap<&'static str, Slot>,
    cards: HashMap<String, Card>,
    /// The unfinished asks, oldest first, with their channel.
    asks: Vec<(u64, &'static str)>,
    next_ask: u64,
    /// Each desk's newest note `at_utc` already told.
    notes: HashMap<String, i64>,
    /// The `events` seq already read: every row of this run goes out once.
    events: u64,
}

/// The kinds of `events` the phone hears.
const TOLD: [&str; 5] = ["filled", "exit_fired", "rejected", "parked", "relink"];

/// A row's decimal with its trailing zeros dropped: `191.40` is `191.4`.
fn number(text: &str) -> &str {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        text
    }
}

/// `Paper` or `Live`.
fn stage(live: &Value) -> &'static str {
    if *live == true { "Live" } else { "Paper" }
}

/// The alias, else the brokerage, then the last four where the name does not
/// already carry them (the kernel's default alias does), as the window's
/// `nameParts` writes it.
fn account(account: &Value) -> Option<String> {
    let name =
        (account["alias"].as_str().filter(|a| !a.is_empty())).or(account["brokerage"].as_str())?;
    Some(
        match account["tail"]
            .as_str()
            .filter(|t| !t.is_empty() && !name.contains(t))
        {
            Some(tail) => format!("{name} ····{tail}"),
            None => name.to_string(),
        },
    )
}

/// `<Stage>: ` for a row naming an account, else nothing.
fn lead(row: &Value) -> String {
    match row["account"].is_object() {
        true => format!("{}: ", stage(&row["account"]["live"])),
        false => String::new(),
    }
}

/// `, Buy 1 at 191.4`: whichever of side, quantity and price the row has.
fn trade(row: &Value) -> String {
    let side = match row["side"].as_str() {
        Some("buy") => Some("Buy"),
        Some("sell") => Some("Sell"),
        _ => None,
    };
    let qty = row["qty"].as_str().map(number);
    let mut words: Vec<String> = [side.map(str::to_string), qty.map(str::to_string)]
        .into_iter()
        .flatten()
        .collect();
    if let Some(price) = row["price"].as_str() {
        words.push(format!("at {}", number(price)));
    }
    match words.is_empty() {
        true => String::new(),
        false => format!(", {}", words.join(" ")),
    }
}

/// The body's pieces that exist, joined.
fn join(parts: impl IntoIterator<Item = Option<String>>, by: &str) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join(by)
}

/// The phone's message for one `events` row, `None` for a kind it does not
/// hear: a `plugin` row among them, whose notice is the window's alone. `link` is `/read/link`, which a `relink` names its accounts from;
/// `now` the Unix second it is judged against.
fn told(row: &Value, link: &Value, now: i64) -> Option<Frame> {
    let kind = row["kind"].as_str().filter(|k| TOLD.contains(k))?;
    let title = row["title"].as_str().unwrap_or_default();
    let who = row["who"].as_str().map(|w| match row["sent_by"].as_str() {
        Some(sent) if sent != w => format!("by {w}, sent by {sent}"),
        _ => format!("by {w}"),
    });
    let words = row["words"].as_str().map(str::to_string);
    let named = account(&row["account"]);
    let (title, body) = match kind {
        "filled" | "exit_fired" => (
            format!("{}{title}{}", lead(row), trade(row)),
            join([named, who], ", "),
        ),
        "rejected" => (
            format!("{}{title}{}", lead(row), trade(row)),
            join([named, who, words], ", "),
        ),
        "parked" => (
            format!("{}approval needed, {title}", lead(row)),
            join(
                [
                    named,
                    Some("Open Taji's window to approve or decline.".into()),
                ],
                ". ",
            ),
        ),
        "relink" => relink(row, link, now),
        _ => unreachable!("TOLD names every arm"),
    };
    Some(Frame {
        title,
        body,
        replies: Vec::new(),
    })
}

/// A venue's sign-in about to expire, or expired, and the accounts it ends.
fn relink(row: &Value, link: &Value, now: i64) -> (String, String) {
    let venue = row["venue"].as_str().unwrap_or_default();
    let name = super::events::venue_name(venue);
    let at = row["at_utc"].as_i64().unwrap_or_default();
    let title = match jiff::Timestamp::from_second(at) {
        Ok(when) if at > now => format!(
            "{name} sign-in expires {}",
            when.strftime("%Y-%m-%d %H:00 UTC")
        ),
        _ => format!("{name} sign-in has expired"),
    };
    let accounts = (link["accounts"].as_array().into_iter().flatten())
        .filter(|a| a["brokerage"] == venue)
        .filter_map(|a| Some(format!("{} ({})", account(a)?, stage(&a["live"]))))
        .collect::<Vec<_>>();
    let ends = (!accounts.is_empty()).then(|| accounts.join(", "));
    let body = join(
        [ends, Some(format!("Sign in again: taji link {venue}."))],
        ". ",
    );
    (title, body)
}

/// What the owner rule makes of one inbound.
#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Owner,
    Binds,
    Dropped,
}

/// Only the paired owner is heard; on a channel no one owns, only the live
/// code binds.
fn owner_rule(owner: Option<&str>, code: Option<&str>, m: &Inbound) -> Heard {
    match (owner, code) {
        (Some(owner), _) if m.sender == owner => Heard::Owner,
        (None, Some(code)) if m.text.trim().eq_ignore_ascii_case(code) => Heard::Binds,
        _ => Heard::Dropped,
    }
}

/// `^\s*(y|yes|n|no|always)\s+([a-km-z]{5})\s*$`, any case: the pick's kind and the token.
fn card_reply(text: &str) -> Option<(&'static str, String)> {
    let lower = text.to_lowercase();
    let mut words = lower.split_whitespace();
    let (Some(word), Some(token), None) = (words.next(), words.next(), words.next()) else {
        return None;
    };
    let kind = match word {
        "y" | "yes" => "allow_once",
        "n" | "no" => "reject_once",
        "always" => "allow_always",
        _ => return None,
    };
    (token.len() == TOKEN_LEN && token.bytes().all(|b| LETTERS.contains(&b)))
        .then(|| (kind, token.to_string()))
}

enum Command {
    Help,
    Status,
    New,
    /// Empty when no id was given.
    Agent(String),
    /// A pane kind, lowercased.
    Open(String),
    Split(String),
    /// A layout name as typed.
    Layout(String),
    /// A ticker or name as typed.
    Symbol(String),
    Alert,
}

/// `taji` or `/taji`, any case, then `new`, `agent [<id>]`, `status`, `help`,
/// `open <pane>`, `split <pane>`, `layout <name>`, `symbol <ticker>` or
/// `alert`; each of the last five is also its own `/` word (`/open chain`).
/// With a slash anything else is Help; without it, not a command.
fn command(text: &str) -> Option<Command> {
    let mut words = text.split_whitespace();
    let first = words.next()?.to_lowercase();
    let (slashed, sub) = match first.as_str() {
        "/taji" => (true, words.next().map(str::to_lowercase)),
        "taji" => (false, words.next().map(str::to_lowercase)),
        "/open" | "/split" | "/layout" | "/symbol" | "/alert" => (true, Some(first[1..].into())),
        _ => return None,
    };
    let rest: Vec<&str> = words.collect();
    let arg = rest.join(" ");
    match (sub.as_deref().unwrap_or("help"), rest.len()) {
        ("help", 0) => Some(Command::Help),
        ("new", 0) => Some(Command::New),
        ("status", 0) => Some(Command::Status),
        ("agent", 0) => Some(Command::Agent(String::new())),
        ("agent", 1) => Some(Command::Agent(arg.to_lowercase())),
        ("open", 1..) => Some(Command::Open(arg.to_lowercase())),
        ("split", 1..) => Some(Command::Split(arg.to_lowercase())),
        ("layout", 1..) => Some(Command::Layout(arg)),
        ("symbol", 1..) => Some(Command::Symbol(arg)),
        ("alert", _) => Some(Command::Alert),
        _ => slashed.then_some(Command::Help),
    }
}

/// A refusal's `reason`, when it has one.
fn reason(refused: &Reply) -> Option<String> {
    let body: Value = serde_json::from_slice(&refused.body).ok()?;
    body["reason"].as_str().map(str::to_string)
}

/// A refusal's `reason`, else the sentence for one that has none.
fn said(refused: &Reply) -> String {
    reason(refused).unwrap_or_else(|| "Taji could not run that.".into())
}

pub(super) fn letters(n: usize) -> String {
    let mut out = String::with_capacity(n);
    while out.len() < n {
        let mut bytes = [0u8; 16];
        rand::fill(&mut bytes);
        // 250 is the largest multiple of 25 under 256: no letter is likelier.
        for b in bytes.into_iter().filter(|b| *b < 250).take(n - out.len()) {
            out.push(LETTERS[usize::from(b) % LETTERS.len()] as char);
        }
    }
    out
}

fn raw_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

pub(super) fn card_text(value: &Value) -> String {
    cut(&raw_text(value), DETAIL_CHARS)
}

/// `text` in at most `max` characters: cut at its last whitespace, so never
/// inside a word or a number, else hard, and marked `…`.
pub(crate) fn cut(text: &str, max: usize) -> String {
    let Some((at, after)) = text.char_indices().nth(max.saturating_sub(1)) else {
        return text.to_string();
    };
    if text[at..].chars().nth(1).is_none() {
        return text.to_string();
    }
    let head = &text[..at];
    let head = match head.rfind(char::is_whitespace) {
        Some(space) if !after.is_whitespace() && space > 0 => &head[..space],
        _ => head,
    };
    format!("{}…", head.trim_end())
}

fn no_channel(id: &str) -> Reply {
    Reply::refusal(Code::NoChannel, format_args!("no linked channel `{id}`"))
}

pub struct Channels {
    arms: Vec<Arc<dyn Arm>>,
    sealed: Sealed,
    seams: Seams,
    capture: Arc<Capture>,
    runtime: tokio::runtime::Handle,
    changes: Stamper,
    held: Mutex<Held>,
    /// Each arm's turn: an unlink holds it until its arm's session ended, so
    /// no link starts a second one meanwhile.
    turns: HashMap<&'static str, Mutex<()>>,
    /// The callers waiting on a turn.
    waiting: AtomicU64,
    /// Inbounds the owner rule dropped.
    dropped: AtomicU64,
}

impl Channels {
    /// The arms, each channel form's words (`forms`, by arm id), and each linked one as `<state>/channels.json`
    /// holds it.
    pub fn new(
        arms: Vec<Arc<dyn Arm>>,
        forms: HashMap<String, FormWords>,
        state: &Path,
        seams: Seams,
        capture: Arc<Capture>,
        runtime: tokio::runtime::Handle,
        changes: Stamper,
    ) -> Arc<Self> {
        let sealed = Sealed::new("channel_", FILE, state.to_path_buf(), forms);
        let file = sealed.load();
        let mut held = Held::default();
        for arm in &arms {
            let entry = &file[arm.id()];
            let slot = Slot {
                linked: entry.is_object(),
                owner: entry["owner"].as_str().map(str::to_string),
                secret: arm.fields().is_empty().then(Secret::new),
                ..Slot::default()
            };
            held.slots.insert(arm.id(), slot);
        }
        let turns = arms
            .iter()
            .map(|arm| (arm.id(), Mutex::default()))
            .collect();
        Arc::new(Self {
            arms,
            sealed,
            seams,
            capture,
            runtime,
            changes,
            held: Mutex::new(held),
            turns,
            waiting: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
        })
    }

    /// For `id`: `(in-flight step, kept (word, step last said))`, `None` when no arm has `id`.
    #[must_use]
    pub fn standing(&self, id: &str) -> Option<(Option<String>, Option<KeptFailure>)> {
        let held = self.held();
        let slot = held.slots.get(id)?;
        Some((slot.standing.clone(), slot.failed.clone()))
    }

    /// A row of `GET /read/channels` differs.
    fn changed(&self) {
        self.changes.send(ModelEvent::Changed {
            path: "channels".into(),
        });
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().expect("never poisoned")
    }

    fn turn(&self, id: &str) -> std::sync::MutexGuard<'_, ()> {
        self.waiting.fetch_add(1, Ordering::SeqCst);
        let turn = self.turns[id].lock().expect("never poisoned");
        self.waiting.fetch_sub(1, Ordering::SeqCst);
        turn
    }

    fn arm(&self, id: &str) -> Option<&Arc<dyn Arm>> {
        self.arms.iter().find(|arm| arm.id() == id)
    }

    /// Reads each locked secret, runs each linked inbound arm, then tells
    /// each new alert note and `events` row; nothing with no arms.
    pub fn start(self: &Arc<Self>) {
        if self.arms.is_empty() {
            return;
        }
        let mut feed = self.changes.subscribe();
        let me = self.clone();
        self.runtime.spawn(async move {
            let boot = me.clone();
            let _ = tokio::task::spawn_blocking(move || {
                boot.unlock();
                boot.note_desks();
                boot.tell();
            })
            .await;
            loop {
                let mut events = false;
                let desks: Vec<String> = match feed.recv().await {
                    Ok(Stamped(_, ModelEvent::Changed { path })) => {
                        events = path == "events";
                        if path == "link" {
                            let me = me.clone();
                            let _ = tokio::task::spawn_blocking(move || me.unlock()).await;
                        }
                        let desk = path
                            .strip_prefix("desk/")
                            .and_then(|p| p.strip_suffix("/notes"));
                        desk.map(str::to_string).into_iter().collect()
                    }
                    Ok(Stamped(_, ModelEvent::Link { .. })) => {
                        let me = me.clone();
                        let _ = tokio::task::spawn_blocking(move || me.unlock()).await;
                        Vec::new()
                    }
                    Ok(_) => Vec::new(),
                    // What the feed lost is unknown: every desk and `events` are read again.
                    Err(RecvError::Lagged(_)) => {
                        events = true;
                        me.held().notes.keys().cloned().collect()
                    }
                    Err(RecvError::Closed) => return,
                };
                if events {
                    let me = me.clone();
                    let _ = tokio::task::spawn_blocking(move || me.tell()).await;
                }
                for desk in desks {
                    let me = me.clone();
                    let _ = tokio::task::spawn_blocking(move || me.alert(&desk)).await;
                }
            }
        });
    }

    /// Each linked secret the vault now lets be read is held, and its arm run.
    fn unlock(self: &Arc<Self>) {
        let vault = (self.seams.vault)();
        for arm in &self.arms {
            let id = arm.id();
            let mut held = self.held();
            let slot = held.slots.get_mut(id).expect("one slot per arm");
            if !slot.linked {
                continue;
            }
            if slot.secret.is_none() {
                slot.secret = self.sealed.read(vault.as_ref(), id).ok().flatten();
                if slot.secret.is_some() {
                    self.changed();
                }
            }
            if slot.secret.is_some()
                && slot.run.is_none()
                && slot.linking.is_none()
                && arm.caps().inbound
            {
                slot.run = Some(self.run(arm.clone()));
            }
        }
    }

    /// `arm`'s inbound transport until it is refused: run again [`RERUN`]
    /// after it ends unreached.
    fn run(self: &Arc<Self>, arm: Arc<dyn Arm>) -> tokio::task::JoinHandle<()> {
        let me = self.clone();
        self.runtime.spawn(async move {
            let id = arm.id();
            loop {
                let Some(secret) = me.held().slots[id].secret.clone() else {
                    return;
                };
                let heard = me.clone();
                let inbox = Inbox::new(move |m| heard.heard(id, m));
                let (failed, word, again) = match arm.run(secret, inbox).await {
                    Failed::Unreached(why) => (why, None, true),
                    Failed::Refused(why) => (why, None, false),
                    Failed::Word(word) => (
                        me.sealed.word_sentence(id, &word),
                        Some((word, None)),
                        false,
                    ),
                };
                let differs = {
                    let mut held = me.held();
                    let slot = held.slots.get_mut(id).expect("one slot per arm");
                    let differs = slot.error.as_deref() != Some(failed.as_str())
                        || (word.is_some() && slot.failed != word);
                    slot.error = Some(failed);
                    if let Some(word) = word {
                        slot.failed = Some(word);
                    }
                    differs
                };
                if differs {
                    me.changed();
                }
                if !again {
                    return;
                }
                tokio::time::sleep(RERUN).await;
            }
        })
    }

    /// One authenticated inbound off `id`'s arm: the owner rule first, then
    /// its work on a blocking thread.
    fn heard(self: &Arc<Self>, id: &'static str, m: Inbound) {
        let job = {
            let mut held = self.held();
            let Some(slot) = held.slots.get_mut(id) else {
                return;
            };
            if slot
                .pairing
                .as_ref()
                .is_some_and(|p| p.until < Instant::now())
            {
                slot.pairing = None;
            }
            let code = slot.pairing.as_ref().map(|p| p.code.as_str());
            match owner_rule(slot.owner.as_deref(), code, &m) {
                Heard::Dropped => {
                    self.dropped.fetch_add(1, Ordering::Relaxed);
                    log::info!("channel {id}: an inbound not the owner's was dropped");
                    return;
                }
                Heard::Binds => {
                    slot.owner = Some(m.sender.clone());
                    slot.pairing = None;
                    if let Err(e) = self.write(&held) {
                        held.slots.get_mut(id).expect("held above").error =
                            Some(format!("{FILE}: {e}"));
                    }
                    self.changed();
                    Job::Say(LINKED.into())
                }
                Heard::Owner if !slot.seen.insert(m.id.clone()) => return,
                Heard::Owner if now() - m.at_utc > LATE_SECS => Job::Say(LATE.into()),
                Heard::Owner => match (card_reply(&m.text), command(&m.text)) {
                    (Some((kind, token)), _) => Job::Card(kind, token),
                    (None, Some(command)) => Job::Command(command),
                    (None, None) => Job::Ask(m.text),
                },
            }
        };
        let me = self.clone();
        self.runtime.spawn_blocking(move || me.work(id, job));
    }

    fn work(self: &Arc<Self>, id: &'static str, job: Job) {
        match job {
            Job::Say(text) => self.say(id, &text),
            Job::Card(kind, token) => {
                let card = {
                    let mut held = self.held();
                    let ours = held
                        .cards
                        .get(&token)
                        .is_some_and(|card| card.channel == id);
                    if ours {
                        held.cards.remove(&token)
                    } else {
                        None
                    }
                };
                let pick = card.as_ref().and_then(|card| {
                    let pick = card.picks.iter().find(|p| p.kind == kind)?;
                    Some(crate::agent::CardAnswer {
                        session: card.session.clone(),
                        request: card.request.clone(),
                        option: Some(pick.option.clone()),
                        action: None,
                        content: None,
                    })
                });
                match pick.map(|body| (self.seams.pick)(body)) {
                    Some(answered) if answered.status == 200 => {}
                    // Its order's session has ended.
                    Some(late) if late.status == 409 => self.say(id, &said(&late)),
                    _ => self.say(id, NO_SUCH),
                }
            }
            Job::Command(command) => {
                let text = self.command(id, command);
                self.say(id, &text);
            }
            Job::Ask(text) => self.ask(id, &text),
        }
    }

    /// The kernel's own answer to a command; the agent never hears it. A
    /// window command acts on the desk the chat is on, as `taji new` does.
    fn command(&self, id: &'static str, command: Command) -> String {
        let told = match command {
            Command::Help => return HELP.into(),
            Command::Alert => return "`/alert` runs in Taji's window.".into(),
            Command::Status => (self.seams.now)().map(|now| self.status(id, &now)),
            Command::New => (self.seams.fresh)(None).map(|now| self.started(&now)),
            Command::Agent(agent) => (self.seams.fresh)(Some(&agent)).map(|now| self.started(&now)),
            window => {
                return (self.seams.now)()
                    .map_err(|refused| said(&refused))
                    .and_then(|now| self.on_desk(&now.desk, window))
                    .unwrap_or_else(|words| words);
            }
        };
        told.unwrap_or_else(|refused| said(&refused))
    }

    /// A window command run as the window posts it; `Ok` and `Err` are both
    /// the sentence to answer.
    fn on_desk(&self, desk: &str, command: Command) -> Result<String, String> {
        let name = self.desk_name(desk);
        let done = format!("Done on desk {name}");
        let post = |path: String, body: Value| self.request("POST", path, Some(body));
        match command {
            Command::Open(kind) => {
                post(
                    format!("/verb/desk/{desk}/layout/popup"),
                    json!({ "kind": kind }),
                )?;
                Ok(format!("{done}."))
            }
            Command::Split(kind) => {
                post(
                    format!("/verb/desk/{desk}/layout/add_pane"),
                    json!({ "kind": kind }),
                )?;
                Ok(format!("{done}."))
            }
            Command::Layout(arg) => {
                let read = self.request("GET", format!("/read/desk/{desk}/layouts"), None)?;
                let rows = read.as_array().map_or(&[][..], Vec::as_slice);
                let named = |row: &Value| row["name"].as_str().unwrap_or_default().to_lowercase();
                let want = arg.to_lowercase();
                let pick = (rows.iter().find(|row| named(row) == want))
                    .or_else(|| rows.iter().find(|row| named(row).starts_with(&want)));
                let Some(pick) = pick else {
                    let names: Vec<&str> =
                        rows.iter().filter_map(|row| row["name"].as_str()).collect();
                    return Ok(format!("No layout \"{arg}\": {}.", names.join(", ")));
                };
                post(
                    format!("/verb/desk/{desk}/layouts/pick"),
                    json!({ "id": pick["id"] }),
                )?;
                Ok(format!(
                    "{done}: {}.",
                    pick["name"].as_str().unwrap_or_default()
                ))
            }
            Command::Symbol(arg) => {
                let layout = self.request("GET", format!("/read/desk/{desk}/layout"), None)?;
                let Some(pane) = layout["chart_pane_id"].as_u64() else {
                    return Ok(format!("No chart on desk {name}."));
                };
                let search = utf8_percent_encode(&arg, NON_ALPHANUMERIC);
                let found = self.request("GET", format!("/get/search?search={search}"), None)?;
                let item = (found["rows"].as_array().into_iter().flatten())
                    .find_map(|row| row["item"].as_str());
                let Some(item) = item else {
                    return Ok(format!("No symbol matches \"{arg}\"."));
                };
                post(
                    format!("/verb/desk/{desk}/chart/{pane}/set_symbol"),
                    json!({ "symbol": item }),
                )?;
                Ok(format!("{done}: {item}."))
            }
            Command::Help | Command::Status | Command::New | Command::Agent(_) | Command::Alert => {
                unreachable!("answered before a desk is read")
            }
        }
    }

    fn started(&self, now: &Now) -> String {
        format!(
            "New thread on {}, desk {}. Your next message starts it.",
            now.agent,
            self.desk_name(&now.desk)
        )
    }

    fn status(&self, id: &'static str, now: &Now) -> String {
        let mut lines = vec![
            format!("Desk: {}", self.desk_name(&now.desk)),
            format!("Agent: {}", now.agent),
        ];
        lines.extend(now.mode.iter().map(|mode| format!("Mode: {mode}")));
        lines.extend(now.thread.iter().map(|thread| format!("Thread: {thread}")));
        let waiting = (self.held().cards.values())
            .filter(|card| card.channel == id)
            .count();
        if waiting > 0 {
            let s = if waiting == 1 { "" } else { "s" };
            lines.push(format!("Waiting on you: {waiting} request{s}"));
        }
        lines.join("\n")
    }

    /// The desk's name, else its id where the app read carries none.
    fn desk_name(&self, desk: &str) -> String {
        let desks = self.app("/read/desks".into());
        (desks.as_array().into_iter().flatten())
            .find(|row| row["id"] == desk)
            .and_then(|row| row["name"].as_str())
            .unwrap_or(desk)
            .to_string()
    }

    /// The owner's question on the attached desk's chat: each card relayed
    /// under a minted token, then the last message.
    fn ask(self: &Arc<Self>, id: &'static str, text: &str) {
        let arm = self.arm(id).expect("one arm per slot");
        let origin = Origin {
            channel: id.to_string(),
            name: arm.name().to_string(),
            images: arm.caps().images,
        };
        let ask = {
            let mut held = self.held();
            held.next_ask += 1;
            let ask = held.next_ask;
            held.asks.push((ask, id));
            ask
        };
        let mut typing = Some(self.runtime.spawn(self.clone().types(id, ask)));
        // Ended before the answer goes: no typing signal follows it.
        let stop = |typing: &mut Option<tokio::task::JoinHandle<()>>| {
            if let Some(typing) = typing.take() {
                typing.abort();
                let _ = self.runtime.block_on(typing);
            }
        };
        match (self.seams.ask)(text, &origin) {
            Err(refused) => {
                let said =
                    reason(&refused).unwrap_or("Taji could not ask the conversation.".into());
                stop(&mut typing);
                self.say(id, &said);
            }
            Ok(said) => {
                for said in said {
                    match said {
                        Said::Card {
                            session,
                            request,
                            title,
                            input,
                            acts,
                            picks,
                        } => {
                            let (text, frame) =
                                self.card(id, ask, session, request, &title, &input, &acts, picks);
                            let _ =
                                self.runtime
                                    .block_on(self.send_to(id, &text, None, Some(&frame)));
                        }
                        Said::Answer(text) | Said::Failed(text) => {
                            stop(&mut typing);
                            self.say(id, &text);
                        }
                        Said::Stopped => {
                            stop(&mut typing);
                            self.say(id, STOPPED);
                        }
                        Said::Question(_) => {}
                    }
                }
            }
        }
        stop(&mut typing);
        let mut held = self.held();
        held.asks.retain(|(at, _)| *at != ask);
        held.cards.retain(|_, card| card.ask != ask);
    }

    /// A card's Markdown text and its [`Frame`]: `Allow `<name>`?` as title,
    /// stage/account and bounded input entries as body, and the offered replies
    /// (or `Open Taji to answer.` when a pick names none). A card that cannot show
    /// the whole request takes a no alone.
    #[allow(clippy::too_many_arguments)]
    fn card(
        &self,
        id: &'static str,
        ask: u64,
        session: String,
        request: String,
        title: &str,
        input: &Value,
        acts: &Value,
        mut picks: Vec<Pick>,
    ) -> (String, Frame) {
        let name: String = title.chars().take(CARD_TITLE_CHARS).collect();
        let mut whole = name == title;
        let mut shown = |value: &Value| {
            let raw = raw_text(value);
            let text = cut(&raw, DETAIL_CHARS);
            whole &= text == raw;
            text
        };
        let title = format!("Allow {}?", code(&name));
        let mut body = Vec::new();
        let mut act = String::new();
        if let Some(stage) = acts["stage"].as_str() {
            act.push_str(&format!("**{stage}**"));
        }
        if let Some(account) = acts["account"].as_str() {
            if !act.is_empty() {
                act.push(' ');
            }
            act.push_str(&format!("on {}", code(account)));
        }
        if !act.is_empty() {
            body.push(act);
        }
        let mut skipped = false;
        match input {
            Value::Null => {}
            Value::Object(map) => {
                for (key, value) in map {
                    if body.join("\n").chars().count() > CARD_BODY_CHARS {
                        body.push("…".to_string());
                        skipped = true;
                        break;
                    }
                    let text = shown(value);
                    if !text.contains(['\n', '\r']) && text.chars().count() <= CARD_INLINE_CHARS {
                        body.push(format!("{key}: {}", code(&text)));
                    } else {
                        body.push(format!("{key}:\n{}", fence(&text)));
                    }
                }
            }
            other => body.push(fence(&shown(other))),
        }
        let whole = whole && !skipped;
        let choices = [
            ("allow_once", "Yes", "yes", Tone::Yes),
            ("allow_always", "Always", "always", Tone::Plain),
            ("reject_once", "No", "no", Tone::No),
        ];
        let replied = picks
            .iter()
            .all(|p| choices.iter().any(|(kind, _, _, _)| p.kind == *kind));
        if !whole {
            picks.retain(|p| p.kind == "reject_once");
        }
        if !replied || picks.is_empty() {
            body.push("Open Taji to answer.".to_string());
            let body = body.join("\n");
            let text = format!("{title}\n{body}");
            return (
                text,
                Frame {
                    title,
                    body,
                    replies: Vec::new(),
                },
            );
        }
        if !whole {
            body.push("Too long to show here: open Taji to allow it.".to_string());
        }
        let token = letters(TOKEN_LEN);
        let mut replies = Vec::new();
        let mut phrases = Vec::new();
        for (kind, label, word, tone) in choices {
            if picks.iter().any(|p| p.kind == kind) {
                let phrase = format!("{word} {token}");
                phrases.push(code(&phrase));
                replies.push(channel::Reply {
                    label: label.to_string(),
                    text: phrase,
                    tone,
                });
            }
        }
        let reply_list = match phrases.split_last() {
            Some((last, rest)) if !rest.is_empty() => format!("{} or {last}", rest.join(", ")),
            _ => phrases.concat(),
        };
        let body = body.join("\n");
        let text = [
            title.as_str(),
            body.as_str(),
            &format!("Reply {reply_list}"),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
        let card = Card {
            channel: id,
            ask,
            session,
            request,
            picks,
        };
        self.held().cards.insert(token, card);
        (
            text,
            Frame {
                title,
                body,
                replies,
            },
        )
    }

    /// `ask`'s typing to `id`, until aborted: every [`TYPING_EVERY`] while
    /// none of its cards waits on the owner.
    async fn types(self: Arc<Self>, id: &'static str, ask: u64) {
        loop {
            let waiting = self.held().cards.values().any(|card| card.ask == ask);
            if !waiting {
                self.typing(id).await;
            }
            tokio::time::sleep(TYPING_EVERY).await;
        }
    }

    /// The arm's typing signal to `id`'s owner; a failure is logged, never the slot's `error`.
    async fn typing(&self, id: &'static str) {
        let arm = self.arm(id).expect("one arm per slot");
        let (secret, owner) = {
            let held = self.held();
            let slot = &held.slots[id];
            match (&slot.secret, slot.linked) {
                (Some(secret), true) => (secret.clone(), slot.owner.clone().unwrap_or_default()),
                _ => return,
            }
        };
        if let Err(failed) = arm.typing(&secret, &owner).await {
            log::info!("channel {id}: typing: {}", self.sealed.sentence(id, failed));
        }
    }

    fn say(&self, id: &'static str, text: &str) {
        let _ = self.runtime.block_on(self.send_to(id, text, None, None));
    }

    /// `text` (Markdown) to `id`'s owner, rendered into the arm's markup and cut
    /// at its `text_limit`, `image` with the first piece. A `frame` goes as one
    /// framed message when the text is one piece and carries no image. The
    /// platform's ids, or the arm's sentence, which is also its `error`.
    async fn send_to(
        &self,
        id: &'static str,
        text: &str,
        mut image: Option<Vec<u8>>,
        frame: Option<&Frame>,
    ) -> Result<Vec<String>, String> {
        let arm = self.arm(id).expect("one arm per slot");
        let (secret, owner) = {
            let held = self.held();
            let slot = &held.slots[id];
            match (&slot.secret, slot.linked) {
                (Some(secret), true) => (secret.clone(), slot.owner.clone().unwrap_or_default()),
                _ => return Err(format!("{} is not linked", arm.name())),
            }
        };
        let markup = arm.markup();
        let mut pieces = chunk(&render(text, markup), arm.caps().text_limit);
        if pieces.is_empty() {
            pieces.push(String::new());
        }
        let framed = frame
            .filter(|_| pieces.len() == 1 && image.is_none())
            .map(|f| Frame {
                title: render(&f.title, markup),
                body: render(&f.body, markup),
                replies: f.replies.clone(),
            });
        let mut sent = Vec::new();
        for text in pieces {
            let sending = match &framed {
                Some(frame) => arm.send_framed(&secret, &owner, &text, frame).await,
                None => {
                    let msg = Outbound {
                        text,
                        image: image.take(),
                    };
                    arm.send(&secret, &owner, &msg).await
                }
            };
            match sending {
                Ok(at) => sent.push(at),
                Err(failed) => {
                    let word = match &failed {
                        Failed::Word(word) => Some(word.clone()),
                        _ => None,
                    };
                    let why = self.sealed.sentence(id, failed);
                    {
                        let mut held = self.held();
                        let slot = held.slots.get_mut(id).expect("one slot per arm");
                        slot.error = Some(why.clone());
                        if let Some(word) = word {
                            slot.failed = Some((word, None));
                        }
                    }
                    self.changed();
                    return Err(why);
                }
            }
        }
        let mut held = self.held();
        let slot = held.slots.get_mut(id).expect("one slot per arm");
        slot.last_sent_utc = Some(now());
        slot.error = None;
        slot.failed = None;
        self.changed();
        Ok(sent)
    }

    /// The channels a send goes to, linked with a secret held, by id.
    fn linked(&self) -> Vec<&'static str> {
        let held = self.held();
        (self.arms.iter())
            .map(|arm| arm.id())
            .filter(|id| {
                let slot = &held.slots[id];
                slot.linked && slot.secret.is_some()
            })
            .collect()
    }

    /// An in-process request as the owner's: the parsed body of a 2xx, else
    /// the refusal's sentence.
    fn request(&self, method: &str, path: String, body: Option<Value>) -> Result<Value, String> {
        let body = body.map_or_else(Vec::new, |body| body.to_string().into_bytes());
        let reply = (self.seams.app)(in_process(method, path, body, Scope::Local)).settled();
        match reply.status {
            200..=299 => Ok(serde_json::from_slice(&reply.body).unwrap_or_default()),
            _ => Err(said(&reply)),
        }
    }

    fn app(&self, path: String) -> Value {
        self.request("GET", path, None).unwrap_or_default()
    }

    /// Each desk's newest note at boot, which no alert repeats.
    fn note_desks(&self) {
        for desk in self
            .app("/read/desks".into())
            .as_array()
            .into_iter()
            .flatten()
        {
            let Some(desk) = desk["id"].as_str() else {
                continue;
            };
            let notes = self.app(format!("/read/desk/{desk}/notes"));
            let last = (notes.as_array().into_iter().flatten())
                .filter_map(|n| n["at_utc"].as_i64())
                .max()
                .unwrap_or(0);
            self.held().notes.insert(desk.to_string(), last);
        }
    }

    /// Each `events` row past the cursor of a told kind goes to every linked
    /// channel, as an alert does.
    fn tell(&self) {
        let after = self.held().events;
        let read = self.app(format!("/read/events?after={after}"));
        let Some(newest) = read["seq"].as_u64() else {
            return;
        };
        self.held().events = newest;
        for row in read["rows"].as_array().into_iter().flatten() {
            let link = match row["kind"] == "relink" {
                true => self.app("/read/link".into()),
                false => Value::Null,
            };
            let Some(frame) = told(row, &link, now()) else {
                continue;
            };
            self.tell_linked(&format!("{}\n{}", frame.title, frame.body), &frame);
        }
    }

    /// `text` framed to every linked channel at once, so the slowest bounds the wait.
    fn tell_linked(&self, text: &str, frame: &Frame) {
        let sends = (self.linked().into_iter()).map(|id| self.send_to(id, text, None, Some(frame)));
        self.runtime.block_on(futures_util::future::join_all(sends));
    }

    /// `desk`'s notes past the last told: each a watch wrote goes to every
    /// linked channel unless its fire was muted.
    fn alert(&self, desk: &str) {
        let last = self.held().notes.get(desk).copied().unwrap_or(0);
        let notes = self.app(format!("/read/desk/{desk}/notes?from={last}"));
        let fresh: Vec<&Value> = (notes.as_array().into_iter().flatten())
            .filter(|n| n["at_utc"].as_i64().is_some_and(|at| at > last))
            .collect();
        if let Some(newest) = fresh.iter().filter_map(|n| n["at_utc"].as_i64()).max() {
            self.held().notes.insert(desk.to_string(), newest);
        }
        for note in fresh {
            let Some(watch) = note["author"]
                .as_str()
                .and_then(|a| a.strip_prefix("watch:"))
            else {
                continue;
            };
            let read = self.app(format!("/read/desk/{desk}/watches/{watch}"));
            let fire = read["fires"].as_array().and_then(|f| f.last());
            if fire.is_some_and(|f| f["at_utc"] == note["at_utc"] && f["muted"] == true) {
                continue;
            }
            let text = note["text"].as_str().unwrap_or_default();
            let frame = Frame {
                title: text.to_string(),
                body: read["name"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(100)
                    .collect(),
                replies: Vec::new(),
            };
            self.tell_linked(text, &frame);
        }
    }

    /// `channels.json` as `held`'s slots are.
    fn write(&self, held: &Held) -> std::io::Result<()> {
        let file: serde_json::Map<String, Value> = (held.slots.iter())
            .filter(|(_, slot)| slot.linked)
            .map(|(id, slot)| ((*id).to_string(), json!({ "owner": slot.owner })))
            .collect();
        self.sealed.save(file)
    }

    /// `/read/channels` and `/verb/channels/*`; `None` for any other request.
    pub fn route(self: &Arc<Self>, request: &Request) -> Option<Reply> {
        let body = &request.body;
        Some(match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/read/channels") => self.read(request.scope),
            ("POST", "/verb/channels/link") => {
                answers::ask(body).map_or_else(|r| r, |b| self.link(b))
            }
            ("POST", "/verb/channels/unlink") => {
                answers::ask(body).map_or_else(|r| r, |b| self.unlink(&b))
            }
            ("POST", "/verb/channels/send") => {
                answers::ask(body).map_or_else(|r| r, |b| self.send(b))
            }
            _ => return None,
        })
    }

    fn read(&self, scope: Scope) -> Reply {
        // Whoever sends the code first owns the channel, so only the local and sheet tokens see `pair` and `owner`.
        let shows_pair = matches!(scope, Scope::Local | Scope::Sheet);
        let held = self.held();
        let now = Instant::now();
        let rows: Vec<Channel> = (self.arms.iter())
            .map(|arm| {
                let slot = &held.slots[arm.id()];
                let state = if !slot.linked {
                    ChannelState::Unlinked
                } else if slot.secret.is_none() {
                    ChannelState::Locked
                } else if slot.owner.is_none() && arm.caps().inbound {
                    ChannelState::Pairing
                } else {
                    ChannelState::Linked
                };
                Channel {
                    id: arm.id(),
                    name: arm.name(),
                    fields: arm.fields(),
                    inbound: arm.caps().inbound,
                    state,
                    error: slot.error.clone(),
                    qr: slot.qr.clone(),
                    code: slot.code.clone(),
                    pair: (slot.pairing.as_ref())
                        .filter(|p| shows_pair && p.until >= now)
                        .map(|p| p.code.clone()),
                    owner: (slot.owner.as_ref())
                        .filter(|owner| shows_pair && !owner.is_empty())
                        .cloned(),
                    last_sent_utc: slot.last_sent_utc,
                }
            })
            .collect();
        Reply::of(200, &ChannelList(rows))
    }

    fn link(self: &Arc<Self>, body: ChannelLink) -> Reply {
        let ChannelLink {
            channel: word,
            fields: typed,
        } = body;
        let Some(arm) = self.arm(&word).cloned() else {
            return no_channel(&word);
        };
        let id = arm.id();
        let fields = arm.fields();
        let asides = self.sealed.asides(id);
        let filled = |name: &str| {
            (typed.get(name))
                .map(answers::Secret::as_str)
                .filter(|v| !v.is_empty())
        };
        if let Some(stray) =
            (typed.keys()).find(|k| !(fields.contains(&k.as_str()) || asides.contains(k)))
        {
            return takes_no(arm.name(), stray, fields);
        }
        let given: Vec<Option<&str>> = fields.iter().map(|f| filled(f)).collect();
        let missing: Vec<&str> = (fields.iter().copied())
            .filter(|f| filled(f).is_none())
            .collect();
        let blank = missing.len() == fields.len();
        if !(blank || missing.is_empty()) {
            return self.sealed.needs(id, arm.name(), &missing);
        }
        let vault = (self.seams.vault)();
        if !fields.is_empty() && vault.is_none() {
            return vault_locked();
        }
        let secret: Secret = if blank && !fields.is_empty() {
            // Pair again: the sealed secret, unchanged.
            let Some(secret) = (match self.sealed.read(vault.as_ref(), id) {
                Ok(secret) => secret,
                Err(reply) => return reply,
            }) else {
                return self.sealed.needs(id, arm.name(), &missing);
            };
            secret
        } else {
            (fields.iter().zip(&given))
                .filter_map(|(f, v)| Some(((*f).to_string(), (*v)?.to_string())))
                .collect()
        };
        let mut secret = secret;
        secret.extend(
            asides
                .iter()
                .filter_map(|name| Some((name.clone(), filled(name)?.to_string()))),
        );
        // A session holds one socket (a second one is kicked).
        let (rx, my_id) = loop {
            let _turn = self.turn(id);
            let (running, linking, cleared) = {
                let mut held = self.held();
                let slot = held.slots.get_mut(id).expect("one slot per arm");
                if slot.run.is_none() && slot.linking.is_none() {
                    let cleared_qr = slot.clear_pending();
                    let cleared_standing = slot.standing.take().is_some();
                    let (tx, rx) = tokio::sync::oneshot::channel();
                    let arm = arm.clone();
                    let me = self.clone();
                    let handle = self.runtime.spawn(async move {
                        let task_id = tokio::task::id();
                        let sink_me = me.clone();
                        let sink = Report::new(move |said| {
                            let set = {
                                let mut held = sink_me.held();
                                if let Some(slot) = held.slots.get_mut(id)
                                    && slot.linking.as_ref().is_some_and(|h| h.id() == task_id)
                                {
                                    match said {
                                        report::Said::Scan(qr) => {
                                            slot.qr = Some(qr);
                                            true
                                        }
                                        report::Said::Code(code) => {
                                            slot.code = Some(code);
                                            true
                                        }
                                        report::Said::At(step) => {
                                            let differs =
                                                slot.standing.as_deref() != Some(step.as_str());
                                            slot.standing = Some(step);
                                            differs
                                        }
                                        // No channel sends a URL to open or serves; Remote Control's arm says these.
                                        report::Said::Open(_)
                                        | report::Said::Reconnecting(_)
                                        | report::Said::Serving => false,
                                    }
                                } else {
                                    false
                                }
                            };
                            if set {
                                sink_me.changed();
                            }
                        });
                        let res = arm.link(secret, &sink).await;
                        let _ = tx.send(res);
                    });
                    let my_id = handle.id();
                    slot.linking = Some(handle);
                    drop(held);
                    if cleared_qr || cleared_standing {
                        self.changed();
                    }
                    break (rx, my_id);
                }
                let cleared_qr = slot.clear_pending();
                let cleared_standing = slot.standing.take().is_some();
                (
                    slot.run.take(),
                    slot.linking.take(),
                    cleared_qr || cleared_standing,
                )
            };
            if cleared {
                self.changed();
            }
            self.stop([running, linking]);
        };
        let superseded = || {
            Reply::refusal(
                Code::Superseded,
                format_args!("Another link of {} took over.", arm.name()),
            )
        };
        let linked = match self.runtime.block_on(rx) {
            Err(_) => return superseded(),
            Ok(result) => {
                let (linked, changed) = {
                    let mut held = self.held();
                    let slot = held.slots.get_mut(id).expect("one slot per arm");
                    if !slot.linking.as_ref().is_some_and(|h| h.id() == my_id) {
                        return superseded();
                    }
                    slot.linking = None;
                    let standing = slot.standing.take();
                    let cleared_qr = slot.clear_pending();
                    let mut changed = cleared_qr || standing.is_some();
                    let linked = match result {
                        Ok(linked) => Ok(linked),
                        Err(failed) => {
                            let word = match &failed {
                                Failed::Word(word) => Some(word.clone()),
                                _ => None,
                            };
                            let why = self.sealed.sentence(id, failed);
                            if let Some(word) = word {
                                let next = Some((word, standing));
                                changed |= slot.failed != next;
                                slot.failed = next;
                            }
                            Err(why)
                        }
                    };
                    (linked, changed)
                };
                if changed {
                    self.changed();
                }
                match linked {
                    Ok(linked) => linked,
                    Err(why) => {
                        // The link before it runs again.
                        self.unlock();
                        return Reply::refusal(Code::Channel, why);
                    }
                }
            }
        };
        if let Some(vault) = vault.filter(|_| !arm.fields().is_empty())
            && let Err(reply) = self.sealed.seal(&vault, id, &linked.secret)
        {
            return reply;
        }
        let inbound = arm.caps().inbound;
        let pair = (inbound && linked.owner.is_none()).then(|| letters(CODE_LEN));
        let mut held = self.held();
        let old = held.slots.insert(
            id,
            Slot {
                linked: true,
                owner: if inbound {
                    linked.owner
                } else {
                    Some(String::new())
                },
                secret: Some(linked.secret),
                pairing: pair.clone().map(|code| Pairing {
                    code,
                    until: Instant::now() + CODE_LIFE,
                }),
                ..Slot::default()
            },
        );
        self.changed();
        if let Some(old) = old {
            if let Some(run) = old.run {
                run.abort();
            }
            if let Some(linking) = old.linking {
                linking.abort();
            }
        }
        if let Err(e) = self.write(&held) {
            return Reply::refusal(Code::Io, format_args!("{FILE}: {e}"));
        }
        if inbound {
            held.slots.get_mut(id).expect("inserted above").run = Some(self.run(arm.clone()));
        }
        Reply::of(200, &ChannelLinked { channel: id, pair })
    }

    /// Tasks ended and their futures dropped, so their socket or child is gone
    /// before the caller goes on. Never called holding the lock their task takes.
    fn stop(&self, tasks: impl IntoIterator<Item = Option<tokio::task::JoinHandle<()>>>) {
        let tasks: Vec<_> = tasks.into_iter().flatten().collect();
        for task in &tasks {
            task.abort();
        }
        for task in tasks {
            let _ = self.runtime.block_on(task);
        }
    }

    fn unlink(&self, body: &ChannelName) -> Reply {
        let word = body.channel.as_str();
        let Some(arm) = self.arm(word) else {
            return no_channel(word);
        };
        let id = arm.id();
        let _turn = self.turn(id);
        let mut held = self.held();
        let vault = if held.slots[id].linked && !arm.fields().is_empty() {
            match (self.seams.vault)() {
                Some(vault) => Some(vault),
                None => return vault_locked(),
            }
        } else {
            None
        };
        let old = held.slots.insert(id, Slot::default());
        if let Err(e) = self.write(&held) {
            held.slots.extend(old.map(|old| (id, old)));
            return Reply::refusal(Code::Io, format_args!("{FILE}: {e}"));
        }
        held.cards.retain(|_, card| card.channel != id);
        drop(held);
        // The file already says unlinked: a failed forget leaves a secret the next link overwrites.
        let forgot = vault.map_or(Ok(()), |vault| self.sealed.forget(&vault, id));
        self.changed();
        if let Some(old) = old {
            self.stop([old.run, old.linking]);
        }
        let ended = self.runtime.block_on(arm.unlink());
        if let Err(reply) = forgot {
            return reply;
        }
        if let Err(failed) = ended {
            return Reply::refusal(Code::Channel, self.sealed.sentence(id, failed));
        }
        Reply::of(200, &ChannelUnlinked { channel: id })
    }

    /// `pane` captured, `text` its caption, to `channel`, else the oldest
    /// unfinished ask's, else every linked one at once, its ids in the linked
    /// order; one failing fails the send, with the ids the others took.
    fn send(&self, body: ChannelMessage) -> Reply {
        let ChannelMessage {
            text,
            pane,
            channel,
        } = body;
        let text = text.as_deref();
        if text.is_none() && pane.is_none() {
            return bad_ask("a send takes `text`, `pane` or both");
        }
        let linked = self.linked();
        let asking = self.held().asks.first().map(|(_, id)| *id);
        let targets: Vec<&'static str> = match channel.as_deref() {
            Some(word) => match linked.iter().find(|id| **id == word) {
                Some(id) => vec![*id],
                None => return no_channel(word),
            },
            None => match asking.filter(|id| linked.contains(id)) {
                Some(id) => vec![id],
                None if linked.is_empty() => return no_channel("any"),
                None => linked,
            },
        };
        let image = match pane {
            Some(pane) => {
                let blind =
                    (targets.iter()).find(|id| !self.arm(id).is_some_and(|a| a.caps().images));
                if let Some(id) = blind {
                    return Reply::refusal(Code::NoImages, format_args!("{id} takes no images"));
                }
                let shot = self.capture.read(&format!("pane={pane}"));
                if shot.status != 200 {
                    return shot;
                }
                Some(shot.body)
            }
            None => None,
        };
        let sends = (targets.iter())
            .map(|id| self.send_to(id, text.unwrap_or_default(), image.clone(), None));
        let (mut sent, mut failed) = (Vec::new(), None);
        for sending in self.runtime.block_on(futures_util::future::join_all(sends)) {
            match sending {
                Ok(ids) => sent.extend(ids),
                Err(why) => failed = failed.or(Some(why)),
            }
        }
        match failed {
            Some(why) => Reply::refusal_with(Code::Channel, why, json!({ "sent": sent })),
            None => Reply::of(200, &ChannelSent { sent }),
        }
    }
}

/// A channel linked by its row's fields, or paired again off its sealed
/// record when none is given. Beside `channel`: the row's `fields`, each a
/// non-empty string (all or none), and any of its form's optional `on` fields
/// (handed to the arm's `link`, never sealed; a blank one none), and no other key.
#[derive(serde::Deserialize, schemars::JsonSchema)]
pub struct ChannelLink {
    /// The channel's id, as `GET /read/channels` serves it.
    pub channel: String,
    #[serde(flatten)]
    pub fields: BTreeMap<String, answers::Secret>,
}

/// A channel, by its id.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChannelName {
    /// The channel's id, as `GET /read/channels` serves it.
    pub channel: String,
}

/// What `channels/link` answers: the channel linked.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ChannelLinked {
    /// The channel's id.
    pub channel: &'static str,
    /// The code to send from the owner's account while an inbound channel waits for its owner; absent where the channel is linked at once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pair: Option<String>,
}

/// What `channels/unlink` answers: the channel unlinked.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ChannelUnlinked {
    /// The channel's id.
    pub channel: &'static str,
}

/// What `channels/send` answers: the platforms' ids of each message sent.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct ChannelSent {
    /// The platform's id of each message, channel by channel in the linked order.
    pub sent: Vec<String>,
}

/// A message sent to a channel: a caption, a chart pane's picture, or both.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChannelMessage {
    /// The text, the picture's caption when `pane` is given.
    #[serde(default)]
    pub text: Option<String>,
    /// A chart pane's id: the picture `GET /read/ui/capture?pane=<pane>` answers.
    #[serde(default)]
    pub pane: Option<u64>,
    /// A linked channel's id; else the oldest unfinished phone question's channel, else every linked one.
    #[serde(default)]
    pub channel: Option<String>,
}

enum Job {
    Say(String),
    Card(&'static str, String),
    Command(Command),
    Ask(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use taji_plugin::async_trait;
    use taji_plugin::channel::{Caps, Linked, Markup};
    use taji_secrets::{SecretBytes, UnlockedVault};

    use taji_types::testing::{HANG, until};
    const AGENTS: &str = "Agents: `claude` (Claude Code), `codex` (Codex).";
    /// A question the rig's conversation refuses once the test lets it.
    const REFUSED: &str = "refuse this";

    fn here() -> Now {
        Now {
            desk: "d1".into(),
            agent: "Claude Code".into(),
            mode: Some("plan".into()),
            thread: Some("AAPL levels".into()),
        }
    }

    struct LinkGate {
        at: Vec<String>,
        qrs: Vec<String>,
        codes: Vec<String>,
        gate: Option<tokio::sync::oneshot::Receiver<()>>,
        outcome: Result<(), Failed>,
    }

    /// An arm that links as `owner` says, records each send and never ends a run.
    struct Fake {
        id: &'static str,
        inbound: bool,
        fields: &'static [&'static str],
        owner: Option<&'static str>,
        sent: Mutex<mpsc::Sender<(&'static str, String, String)>>,
        runs: AtomicUsize,
        /// Runs whose future is not yet dropped, and that count as each `link` saw it.
        live: Arc<AtomicUsize>,
        live_at_link: Mutex<Vec<usize>>,
        /// Runs still live as each `unlink` saw it.
        live_at_unlink: Mutex<Vec<usize>>,
        /// The secret each `link` was handed.
        linked_with: Mutex<Vec<Secret>>,
        link_gates: Mutex<VecDeque<LinkGate>>,
        send_outcomes: Mutex<VecDeque<Result<(), Failed>>>,
        /// Set, the next send ends only once it is sent or dropped.
        send_gate: Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
        run_outcomes: Mutex<VecDeque<Failed>>,
        /// Each `unlink` the arm was asked to end, and how the next one answers.
        unlinks: AtomicUsize,
        unlink_outcome: Mutex<Option<Failed>>,
        /// Set, the next `unlink` ends only once it is sent or dropped.
        unlink_gate: Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
        /// Each `link` begun and `unlink` ended, in the order they happened.
        session: Mutex<Vec<&'static str>>,
        /// Each typing signal as it starts.
        typings: Mutex<mpsc::Sender<()>>,
        /// Set, a typing signal never completes; each one's end, done or
        /// dropped, is told on `typing_ended`.
        hold_typing: AtomicBool,
        typing_ended: Mutex<mpsc::Sender<()>>,
        markup: Mutex<Markup>,
        limit: AtomicUsize,
        /// Each framed send: its text and its frame.
        frames: Mutex<Vec<(String, Frame)>>,
        /// Set, the next framed send ends only once it is sent or dropped.
        frame_gate: Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
    }

    struct Live(Arc<AtomicUsize>);

    struct Ended(mpsc::Sender<()>);

    impl Drop for Ended {
        fn drop(&mut self) {
            let _ = self.0.send(());
        }
    }

    impl Drop for Live {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    #[async_trait]
    impl Arm for Fake {
        fn id(&self) -> &'static str {
            self.id
        }
        fn name(&self) -> &'static str {
            "Fake"
        }
        fn fields(&self) -> &'static [&'static str] {
            self.fields
        }
        fn caps(&self) -> Caps {
            Caps {
                inbound: self.inbound,
                images: true,
                text_limit: self.limit.load(Ordering::SeqCst),
            }
        }
        fn markup(&self) -> Markup {
            *self.markup.lock().unwrap()
        }
        async fn link(&self, secret: Secret, report: &Report) -> Result<Linked, Failed> {
            let live = self.live.load(Ordering::SeqCst);
            self.live_at_link.lock().unwrap().push(live);
            self.linked_with.lock().unwrap().push(secret.clone());
            self.session.lock().unwrap().push("link");
            let next = self.link_gates.lock().unwrap().pop_front();
            if let Some(step) = next {
                for at in step.at {
                    report.at(&at);
                }
                for qr in step.qrs {
                    report.scan(qr);
                }
                for code in step.codes {
                    report.code(code);
                }
                if let Some(gate) = step.gate {
                    let _ = gate.await;
                }
                step.outcome?;
            }
            // What the user typed aside is never part of what an arm returns to seal.
            let mut kept = secret;
            kept.remove("phone");
            Ok(Linked {
                secret: kept,
                owner: self.owner.map(str::to_string),
            })
        }
        async fn send(&self, _: &Secret, owner: &str, msg: &Outbound) -> Result<String, Failed> {
            let gate = self.send_gate.lock().unwrap().take();
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            if let Some(outcome) = self.send_outcomes.lock().unwrap().pop_front() {
                outcome?;
            }
            let sent = self.sent.lock().unwrap();
            let _ = sent.send((self.id, owner.to_string(), msg.text.clone()));
            Ok(format!("m{}", msg.text.len()))
        }
        async fn send_framed(
            &self,
            _: &Secret,
            owner: &str,
            text: &str,
            frame: &Frame,
        ) -> Result<String, Failed> {
            let gate = self.frame_gate.lock().unwrap().take();
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            self.frames
                .lock()
                .unwrap()
                .push((text.to_string(), frame.clone()));
            let sent = self.sent.lock().unwrap();
            let _ = sent.send((self.id, owner.to_string(), text.to_string()));
            Ok(format!("f{}", text.len()))
        }
        async fn typing(&self, _: &Secret, _: &str) -> Result<(), Failed> {
            let _ = self.typings.lock().unwrap().send(());
            let _ended = Ended(self.typing_ended.lock().unwrap().clone());
            if self.hold_typing.load(Ordering::SeqCst) {
                std::future::pending::<()>().await;
            }
            Ok(())
        }
        async fn run(&self, _: Secret, _: Inbox) -> Failed {
            self.runs.fetch_add(1, Ordering::SeqCst);
            if let Some(failed) = self.run_outcomes.lock().unwrap().pop_front() {
                return failed;
            }
            self.live.fetch_add(1, Ordering::SeqCst);
            let _live = Live(self.live.clone());
            std::future::pending::<Failed>().await
        }
        async fn unlink(&self) -> Result<(), Failed> {
            let live = self.live.load(Ordering::SeqCst);
            self.live_at_unlink.lock().unwrap().push(live);
            self.unlinks.fetch_add(1, Ordering::SeqCst);
            let gate = self.unlink_gate.lock().unwrap().take();
            if let Some(gate) = gate {
                let _ = gate.await;
            }
            self.session.lock().unwrap().push("unlink ended");
            self.unlink_outcome
                .lock()
                .unwrap()
                .take()
                .map_or(Ok(()), Err)
        }
    }

    struct Rig {
        channels: Arc<Channels>,
        fakes: Vec<Arc<Fake>>,
        sent: mpsc::Receiver<(&'static str, String, String)>,
        typings: mpsc::Receiver<()>,
        typing_ended: mpsc::Receiver<()>,
        asked: mpsc::Receiver<String>,
        /// Lets an ask of [`REFUSED`] answer its refusal.
        refuse: mpsc::Sender<()>,
        /// Each ask's stream, in ask order, for a test to say more on.
        open: Arc<Mutex<Vec<mpsc::Sender<Said>>>>,
        picked: mpsc::Receiver<Value>,
        /// The agent id each `fresh` was handed.
        fresh: mpsc::Receiver<Option<String>>,
        reads: mpsc::Receiver<String>,
        /// Each POST the app seam took, as `(path, body)`.
        posted: mpsc::Receiver<(String, Value)>,
        notes: Arc<Mutex<Vec<Value>>>,
        /// The rows `/read/events` answers.
        events: Arc<Mutex<Vec<Value>>>,
        changes: Stamper,
        /// What the vault seam hands out: locked until a test opens one.
        vault: Arc<Mutex<Option<Arc<UnlockedVault>>>>,
        _dir: tempfile::TempDir,
        runtime: Option<tokio::runtime::Runtime>,
    }

    impl Drop for Rig {
        /// An ask held open, as a turn waiting on its card, never ends its thread.
        fn drop(&mut self) {
            if let Some(runtime) = self.runtime.take() {
                runtime.shutdown_background();
            }
        }
    }

    /// `arms` as `(id, inbound, owner)`; each ask yields `script` and is
    /// held open, as a turn waiting on its card is.
    fn rig(arms: &[(&'static str, bool, Option<&'static str>)], script: fn() -> Vec<Said>) -> Rig {
        rig_with_refusals(arms, HashMap::new(), script)
    }

    fn rig_with_refusals(
        arms: &[(&'static str, bool, Option<&'static str>)],
        mut refusals: HashMap<String, BTreeMap<String, String>>,
        script: fn() -> Vec<Said>,
    ) -> Rig {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let (sent_tx, sent) = mpsc::channel();
        let (typings_tx, typings) = mpsc::channel();
        let (ended_tx, typing_ended) = mpsc::channel();
        let fakes: Vec<Arc<Fake>> = (arms.iter())
            .map(|&(id, inbound, owner)| {
                Arc::new(Fake {
                    id,
                    inbound,
                    fields: match id {
                        "keyed" => &["token"],
                        "two_keyed" => &["app_token", "url"],
                        _ => &[],
                    },
                    owner,
                    sent: Mutex::new(sent_tx.clone()),
                    runs: AtomicUsize::new(0),
                    live: Arc::default(),
                    live_at_link: Mutex::default(),
                    live_at_unlink: Mutex::default(),
                    linked_with: Mutex::default(),
                    link_gates: Mutex::default(),
                    send_outcomes: Mutex::default(),
                    send_gate: Mutex::default(),
                    run_outcomes: Mutex::default(),
                    unlinks: AtomicUsize::new(0),
                    unlink_outcome: Mutex::default(),
                    unlink_gate: Mutex::default(),
                    session: Mutex::default(),
                    typings: Mutex::new(typings_tx.clone()),
                    hold_typing: AtomicBool::new(false),
                    typing_ended: Mutex::new(ended_tx.clone()),
                    markup: Mutex::new(Markup::Markdown),
                    limit: AtomicUsize::new(4000),
                    frames: Mutex::default(),
                    frame_gate: Mutex::default(),
                })
            })
            .collect();
        let (asked_tx, asked) = mpsc::channel();
        let open = Arc::new(Mutex::new(Vec::new()));
        let asked_tx = Mutex::new(asked_tx);
        let held_open = open.clone();
        let (refuse, refusing) = mpsc::channel();
        let refusing = Mutex::new(refusing);
        let ask: Ask = Arc::new(move |text: &str, _: &Origin| {
            if text == REFUSED {
                asked_tx.lock().unwrap().send(text.to_string()).unwrap();
                refusing.lock().unwrap().recv().unwrap();
                return Err(Reply::refusal(
                    Code::NotReady,
                    "The conversation is not running.",
                ));
            }
            let (tx, rx) = mpsc::channel();
            for said in script() {
                tx.send(said).unwrap();
            }
            held_open.lock().unwrap().push(tx);
            // After the push: a test woken by `asked` finds the stream open.
            asked_tx.lock().unwrap().send(text.to_string()).unwrap();
            Ok(rx)
        });
        let (picked_tx, picked) = mpsc::channel();
        let picked_tx = Mutex::new(picked_tx);
        let pick = Arc::new(move |body: crate::agent::CardAnswer| {
            let body =
                json!({ "session": body.session, "request": body.request, "option": body.option });
            let late = body["request"] == "late";
            picked_tx.lock().unwrap().send(body).unwrap();
            match late {
                true => Reply::refusal(Code::State, "Regular hours ended"),
                false => Reply::json(200, &json!({})),
            }
        });
        let (fresh_tx, fresh) = mpsc::channel();
        let fresh_tx = Mutex::new(fresh_tx);
        let fresh_seam = Arc::new(move |agent: Option<&str>| {
            fresh_tx
                .lock()
                .unwrap()
                .send(agent.map(str::to_string))
                .unwrap();
            match agent {
                None | Some("claude") => Ok(here()),
                Some("codex") => Ok(Now {
                    agent: "Codex".into(),
                    mode: None,
                    thread: None,
                    ..here()
                }),
                Some(_) => Err(Reply::refusal(Code::BadAgent, AGENTS)),
            }
        });
        let notes = Arc::new(Mutex::new(Vec::<Value>::new()));
        let (reads_tx, reads) = mpsc::channel();
        let reads_tx = Mutex::new(reads_tx);
        let (posted_tx, posted) = mpsc::channel();
        let posted_tx = Mutex::new(posted_tx);
        let held_notes = notes.clone();
        let events = Arc::new(Mutex::new(Vec::<Value>::new()));
        let held_events = events.clone();
        let app: Answer = Arc::new(move |request: Request| {
            let sent: Value = serde_json::from_slice(&request.body).unwrap_or_default();
            if request.method == "POST" {
                let post = (request.path.clone(), sent.clone());
                posted_tx.lock().unwrap().send(post).unwrap();
            }
            let body = match request.path.split('?').next().unwrap() {
                "/read/events" => {
                    let after = (request.path.split_once("?after="))
                        .and_then(|(_, n)| n.parse::<u64>().ok())
                        .unwrap_or(0);
                    let rows = held_events.lock().unwrap();
                    let fresh: Vec<&Value> = (rows.iter())
                        .filter(|r| r["seq"].as_u64().unwrap_or(0) > after)
                        .collect();
                    let newest = rows.iter().filter_map(|r| r["seq"].as_u64()).max();
                    json!({ "seq": newest.unwrap_or(1000), "rows": fresh })
                }
                "/read/desks" => json!([{ "id": "d1", "name": "Main" }]),
                "/read/desk/d1/notes" => json!(*held_notes.lock().unwrap()),
                "/read/desk/d1/watches/w1" => {
                    json!({ "name": "AAPL dip", "fires": [{ "at_utc": 200 }] })
                }
                "/read/desk/d1/watches/w2" => {
                    json!({ "fires": [{ "at_utc": 300, "muted": true }] })
                }
                "/read/desk/d1/watches/w3" => {
                    json!({ "name": "", "fires": [{ "at_utc": 400 }] })
                }
                "/verb/desk/d1/layout/popup" => json!({ "pane_ids": [7] }),
                "/verb/desk/d1/layout/add_pane" if sent["kind"] == "nope" => {
                    return Reply::refusal(
                        Code::Kind,
                        "nope is not a pane kind of an enabled plugin",
                    );
                }
                "/verb/desk/d1/layout/add_pane" => json!({}),
                "/read/desk/d1/layouts" => json!([
                    { "id": 1, "name": "Main", "active": true },
                    { "id": 2, "name": "Options", "active": false }
                ]),
                "/verb/desk/d1/layouts/pick" => json!({}),
                "/read/desk/d1/layout" => json!({ "chart_pane_id": 3 }),
                "/get/search" if request.path.ends_with("search=aapl") => {
                    json!({ "rows": [{ "symbol": "AAPL", "item": "equity:AAPL" }] })
                }
                "/get/search" => json!({ "rows": [] }),
                "/verb/desk/d1/chart/3/set_symbol" => json!({}),
                _ => return Reply::refusal(Code::NoNode, "none"),
            };
            // After the body: a test waiting on the path then writes notes the read did not see.
            let _ = reads_tx.lock().unwrap().send(request.path.clone());
            Reply::json(200, &body)
        });
        let vault = Arc::new(Mutex::new(None));
        let held_vault = vault.clone();
        let seams = Seams {
            ask,
            pick,
            now: Arc::new(|| Ok(here())),
            fresh: fresh_seam,
            app,
            vault: Arc::new(move || held_vault.lock().unwrap().clone()),
        };
        let arms: Vec<Arc<dyn Arm>> = fakes.iter().map(|f| f.clone() as Arc<dyn Arm>).collect();
        let capture = Arc::new(Capture::new(Duration::from_millis(10)));
        let changes = Stamper::booted();
        // Every fake's form asks for an optional `phone` aside.
        let forms: HashMap<String, FormWords> = (arms.iter())
            .map(|arm| {
                let words = FormWords {
                    refusals: refusals.remove(arm.id()).unwrap_or_default(),
                    labels: [
                        ("token", "Bot token"),
                        ("app_token", "App-level token"),
                        ("url", "URL"),
                    ]
                    .map(|(name, label)| (name.to_string(), label.to_string()))
                    .into(),
                    asides: vec!["phone".to_string()],
                };
                (arm.id().to_string(), words)
            })
            .collect();
        let channels = Channels::new(
            arms,
            forms,
            dir.path(),
            seams,
            capture,
            runtime.handle().clone(),
            changes.clone(),
        );
        Rig {
            channels,
            fakes,
            sent,
            typings,
            typing_ended,
            asked,
            refuse,
            open,
            picked,
            fresh,
            reads,
            posted,
            notes,
            events,
            changes,
            vault,
            _dir: dir,
            runtime: Some(runtime),
        }
    }

    fn post(rig: &Rig, verb: &str, body: Value) -> (u16, Value) {
        let request = in_process(
            "POST",
            format!("/verb/channels/{verb}"),
            body.to_string().into_bytes(),
            Scope::Local,
        );
        let reply = rig.channels.route(&request).expect("a channels route");
        held(&request.path, &body.to_string(), &reply);
        (
            reply.status,
            serde_json::from_slice(&reply.body).unwrap_or_default(),
        )
    }

    /// A reply held to the contract, as `wire::tests::post` holds it.
    fn held(path: &str, sent: &str, reply: &Reply) {
        let body = String::from_utf8_lossy(&reply.body);
        crate::wire::answers::conforms("POST", path, sent, reply.status, "application/json", &body)
            .unwrap_or_else(|e| panic!("{e}"));
    }

    fn row(rig: &Rig, id: &str) -> Value {
        let reply = rig.channels.read(Scope::Local);
        let rows: Value = serde_json::from_slice(&reply.body).unwrap();
        rows.as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()
            .clone()
    }

    fn state(rig: &Rig, id: &str) -> Value {
        row(rig, id)["state"].clone()
    }

    fn inbound(id: &str, sender: &str, text: &str) -> Inbound {
        Inbound {
            id: id.into(),
            sender: sender.into(),
            at_utc: now(),
            text: text.into(),
        }
    }

    fn no_script() -> Vec<Said> {
        Vec::new()
    }

    fn a_card() -> Vec<Said> {
        let pick = |kind: &str| Pick {
            kind: kind.into(),
            option: format!("{kind}-id"),
        };
        vec![Said::Card {
            session: "s1".into(),
            request: "r1".into(),
            title: "Bash".into(),
            input: json!({ "command": "ls", "description": "List" }),
            acts: Value::Null,
            picks: vec![
                pick("allow_once"),
                pick("allow_always"),
                pick("reject_once"),
            ],
        }]
    }

    /// Claude Code's ExitPlanMode card as its chat frames it, read by the ask's relay.
    fn a_plan_card() -> Vec<Said> {
        let frame = |event: &str, data: Value| format!("event: {event}\ndata: {data}\n\n");
        let options = json!([
            { "optionId": "exit-plan-clear-auto", "name": "Yes, clear context (12% used) and use auto mode", "kind": "allow_always" },
            { "optionId": "exit-plan-auto", "name": "Yes, and use auto mode", "kind": "allow_always" },
            { "optionId": "exit-plan-default", "name": "Yes, manually approve edits", "kind": "allow_once" },
            { "optionId": "reject", "name": "No, keep planning", "kind": "reject_once" },
        ]);
        let call = json!({ "toolCallId": "p1", "kind": "switch_mode", "title": "Ready to code?",
            "rawInput": { "plan": "1. Write it" }, "_meta": { "claudeCode": { "toolName": "ExitPlanMode" } } });
        let mut relay = crate::agent::Relay::new("claude");
        [
            frame("prompt", json!({ "text": "plan it", "origin": { "ask": 1 } })),
            frame(
                "permission",
                json!({ "sessionId": "s1", "request": "r1", "acts": null, "toolCall": call, "options": options }),
            ),
        ]
        .iter()
        .filter_map(|one| relay.step(one, "s1", 1))
        .collect()
    }

    /// The token a card's text names.
    fn token(text: &str) -> String {
        text.rsplit(' ')
            .next()
            .unwrap()
            .trim_end_matches('`')
            .to_string()
    }

    fn an_answer() -> Vec<Said> {
        vec![Said::Answer("AAPL is up.".into())]
    }

    /// The next typing signal.
    fn typed(rig: &Rig) {
        (rig.typings.recv_timeout(HANG)).expect("a typing signal");
    }

    /// On a paused clock: typing at once, again a [`TYPING_EVERY`] on, none
    /// while a card of the ask waits, again within a [`TYPING_EVERY`] once it
    /// is picked, and none once the ask aborts it.
    #[test]
    fn a_question_types_until_its_answer_and_not_while_its_card_waits() {
        let rig = rig(&[("paired", true, Some("owner"))], no_script);
        assert_eq!(post(&rig, "link", json!({ "channel": "paired" })).0, 200);
        let signals = || rig.typings.try_iter().count();
        let paused = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap();
        paused.block_on(async {
            let half = TYPING_EVERY / 2;
            let typing = tokio::spawn(rig.channels.clone().types("paired", 1));
            tokio::time::sleep(half).await;
            assert_eq!(signals(), 1, "at once");
            tokio::time::sleep(TYPING_EVERY).await;
            assert_eq!(signals(), 1, "a TYPING_EVERY on");
            let card = Card {
                channel: "paired",
                ask: 1,
                session: "s1".into(),
                request: "r1".into(),
                picks: Vec::new(),
            };
            rig.channels.held().cards.insert("t".into(), card);
            tokio::time::sleep(TYPING_EVERY * 3).await;
            assert_eq!(signals(), 0, "typing while the card waits");
            rig.channels.held().cards.remove("t");
            tokio::time::sleep(TYPING_EVERY).await;
            assert_eq!(signals(), 1, "again once picked");
            typing.abort();
            tokio::time::sleep(TYPING_EVERY * 3).await;
            assert_eq!(signals(), 0, "typing after the abort");
        });
    }

    /// The answer goes once the ask's typing has ended: a signal still in
    /// flight is dropped first, never landing after it.
    #[test]
    fn a_question_stops_typing_at_its_answer() {
        let rig = rig(&[("paired", true, Some("owner"))], no_script);
        rig.fakes[0].hold_typing.store(true, Ordering::SeqCst);
        assert_eq!(post(&rig, "link", json!({ "channel": "paired" })).0, 200);
        rig.channels
            .heard("paired", inbound("0", "owner", "is AAPL up?"));
        rig.asked.recv_timeout(HANG).unwrap();
        typed(&rig);
        for said in an_answer() {
            rig.open.lock().unwrap()[0].send(said).unwrap();
        }
        let (_, _, answer) = rig.sent.recv_timeout(HANG).unwrap();
        assert_eq!(answer, "AAPL is up.");
        rig.typing_ended
            .try_recv()
            .expect("the typing signal ended before the answer went");
    }

    /// A refused ask's typing ends before its refusal is said.
    #[test]
    fn a_refused_question_stops_typing_before_its_refusal() {
        let rig = rig(&[("paired", true, Some("owner"))], no_script);
        rig.fakes[0].hold_typing.store(true, Ordering::SeqCst);
        assert_eq!(post(&rig, "link", json!({ "channel": "paired" })).0, 200);
        rig.channels.heard("paired", inbound("0", "owner", REFUSED));
        rig.asked.recv_timeout(HANG).unwrap();
        typed(&rig);
        rig.refuse.send(()).unwrap();
        let (_, _, refusal) = rig.sent.recv_timeout(HANG).unwrap();
        assert_eq!(refusal, "The conversation is not running.");
        rig.typing_ended
            .try_recv()
            .expect("the typing signal ended before the refusal went");
    }

    #[test]
    fn only_the_owner_reaches_the_agent() {
        let rig = rig(
            &[("paired", true, Some("owner")), ("unpaired", true, None)],
            a_card,
        );
        assert_eq!(post(&rig, "link", json!({ "channel": "paired" })).0, 200);
        let (status, linked) = post(&rig, "link", json!({ "channel": "unpaired" }));
        assert_eq!(status, 200);
        let code = linked["pair"].as_str().unwrap().to_string();
        assert_eq!(code.len(), CODE_LEN);
        assert_eq!(
            linked.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["channel", "pair"],
            "the answer says no hint: `after` is the manifest's"
        );
        // An ask whose card the owner's reply answers below.
        rig.channels
            .heard("paired", inbound("0", "owner", "is AAPL up?"));
        assert_eq!(rig.asked.recv_timeout(HANG).unwrap(), "is AAPL up?");
        let (_, _, card) = rig.sent.recv_timeout(HANG).unwrap();
        let t = token(&card);
        let (question, reply) = ("what is my P&L?".to_string(), format!("yes {t}"));

        enum Want {
            Asked,
            Picked,
            Told,
            Bound,
            Dropped,
        }
        let table = [
            ("paired", "stranger", question.clone(), Want::Dropped),
            ("paired", "stranger", reply.clone(), Want::Dropped),
            ("paired", "stranger", code.clone(), Want::Dropped),
            ("unpaired", "someone", question.clone(), Want::Dropped),
            ("unpaired", "someone", reply.clone(), Want::Dropped),
            ("paired", "stranger", "taji new".to_string(), Want::Dropped),
            (
                "unpaired",
                "someone",
                "/taji new".to_string(),
                Want::Dropped,
            ),
            ("paired", "owner", "taji status".to_string(), Want::Told),
            ("paired", "owner", question.clone(), Want::Asked),
            ("paired", "owner", reply.clone(), Want::Picked),
            ("paired", "owner", code.clone(), Want::Asked),
            ("unpaired", "someone", code.clone(), Want::Bound),
        ];
        for (n, (channel, sender, text, want)) in table.into_iter().enumerate() {
            let dropped = rig.channels.dropped.load(Ordering::SeqCst);
            rig.channels
                .heard(channel, inbound(&format!("m{n}"), sender, &text));
            match want {
                Want::Dropped => assert_eq!(
                    rig.channels.dropped.load(Ordering::SeqCst),
                    dropped + 1,
                    "{n}"
                ),
                Want::Asked => {
                    assert_eq!(rig.asked.recv_timeout(HANG).unwrap(), text, "{n}");
                    rig.sent.recv_timeout(HANG).unwrap();
                }
                Want::Picked => {
                    let body = rig.picked.recv_timeout(HANG).unwrap();
                    assert_eq!(
                        body,
                        json!({ "session": "s1", "request": "r1", "option": "allow_once-id" })
                    );
                }
                Want::Told => {
                    let (to, _, said) = rig.sent.recv_timeout(HANG).unwrap();
                    assert!(said.starts_with("Desk: Main"), "{said}");
                    assert_eq!(to, "paired");
                }
                Want::Bound => {
                    let (to, owner, text) = rig.sent.recv_timeout(HANG).unwrap();
                    assert_eq!(
                        (to, owner.as_str(), text.as_str()),
                        ("unpaired", "someone", LINKED)
                    );
                }
            }
        }
        assert!(rig.asked.try_recv().is_err());
        assert!(rig.picked.try_recv().is_err());
        assert!(rig.fresh.try_recv().is_err());
        assert!(rig.sent.try_recv().is_err());
        assert_eq!(state(&rig, "unpaired"), "linked");
    }

    #[test]
    fn a_command_is_answered_and_never_asked() {
        let rig = rig(&[("paired", true, Some("owner"))], a_card);
        assert_eq!(post(&rig, "link", json!({ "channel": "paired" })).0, 200);
        // One card waiting, which `taji status` counts.
        rig.channels
            .heard("paired", inbound("q", "owner", "is AAPL up?"));
        assert_eq!(rig.asked.recv_timeout(HANG).unwrap(), "is AAPL up?");
        rig.sent.recv_timeout(HANG).unwrap();
        let started =
            |agent: &str| format!("New thread on {agent}, desk Main. Your next message starts it.");
        let status = "Desk: Main\nAgent: Claude Code\nMode: plan\nThread: AAPL levels\nWaiting on you: 1 request";
        let table = [
            ("taji new", Some(None), started("Claude Code")),
            ("/taji new", Some(None), started("Claude Code")),
            ("Taji New", Some(None), started("Claude Code")),
            ("taji agent codex", Some(Some("codex")), started("Codex")),
            ("taji agent", Some(Some("")), AGENTS.into()),
            ("taji agent nope", Some(Some("nope")), AGENTS.into()),
            ("taji status", None, status.into()),
            ("/taji nonsense", None, HELP.into()),
            ("taji help", None, HELP.into()),
            ("taji", None, HELP.into()),
        ];
        for (n, (text, fresh, said)) in table.into_iter().enumerate() {
            rig.channels
                .heard("paired", inbound(&format!("c{n}"), "owner", text));
            let (_, _, got) = rig.sent.recv_timeout(HANG).unwrap();
            assert_eq!(got, said, "{text}");
            let called = rig.fresh.try_recv().ok();
            assert_eq!(called, fresh.map(|a| a.map(str::to_string)), "{text}");
        }
        assert!(rig.asked.try_recv().is_err());
        rig.channels
            .heard("paired", inbound("last", "owner", "taji what is AAPL at"));
        assert_eq!(
            rig.asked.recv_timeout(HANG).unwrap(),
            "taji what is AAPL at"
        );
    }

    #[test]
    fn a_window_command_runs_on_the_chats_desk_and_is_answered() {
        let rig = rig(&[("paired", true, Some("owner"))], a_card);
        assert_eq!(post(&rig, "link", json!({ "channel": "paired" })).0, 200);
        let gone = "No layout \"zzz\": Main, Options.";
        let table = [
            (
                "/open chain",
                Some(("/verb/desk/d1/layout/popup", json!({ "kind": "chain" }))),
                "Done on desk Main.",
            ),
            (
                "taji open Chain",
                Some(("/verb/desk/d1/layout/popup", json!({ "kind": "chain" }))),
                "Done on desk Main.",
            ),
            (
                "/split nope",
                Some(("/verb/desk/d1/layout/add_pane", json!({ "kind": "nope" }))),
                "nope is not a pane kind of an enabled plugin",
            ),
            (
                "/layout opt",
                Some(("/verb/desk/d1/layouts/pick", json!({ "id": 2 }))),
                "Done on desk Main: Options.",
            ),
            ("/layout zzz", None, gone),
            (
                "/symbol aapl",
                Some((
                    "/verb/desk/d1/chart/3/set_symbol",
                    json!({ "symbol": "equity:AAPL" }),
                )),
                "Done on desk Main: equity:AAPL.",
            ),
            ("/symbol zzzz", None, "No symbol matches \"zzzz\"."),
            ("/open", None, HELP),
            ("/alert", None, "`/alert` runs in Taji's window."),
        ];
        for (n, (text, posts, said)) in table.into_iter().enumerate() {
            rig.channels
                .heard("paired", inbound(&format!("w{n}"), "owner", text));
            let (_, _, got) = rig.sent.recv_timeout(HANG).unwrap();
            assert_eq!(got, said, "{text}");
            let posted = rig.posted.try_recv().ok();
            let want = posts.map(|(path, body)| (path.to_string(), body));
            assert_eq!(posted, want, "{text}");
            assert!(rig.posted.try_recv().is_err(), "{text}");
        }
        for (n, text) in ["/screen gain", "/clear"].into_iter().enumerate() {
            rig.channels
                .heard("paired", inbound(&format!("a{n}"), "owner", text));
            assert_eq!(rig.asked.recv_timeout(HANG).unwrap(), text);
            rig.sent.recv_timeout(HANG).unwrap();
        }
        assert!(rig.posted.try_recv().is_err());
        assert!(rig.fresh.try_recv().is_err());
    }

    #[test]
    fn an_out_only_arm_is_linked_on_link_and_never_run() {
        let rig = rig(
            &[("hook", false, None), ("chat", true, Some("me"))],
            no_script,
        );
        let (status, linked) = post(&rig, "link", json!({ "channel": "hook" }));
        assert_eq!(status, 200);
        assert!(linked.get("pair").is_none());
        assert_eq!(state(&rig, "hook"), "linked");
        let (status, sent) = post(&rig, "send", json!({ "text": "hi" }));
        assert_eq!((status, sent), (200, json!({ "sent": ["m2"] })));
        assert_eq!(
            rig.sent.recv_timeout(HANG).unwrap(),
            ("hook", String::new(), "hi".into())
        );
        // The inbound arm linked after it runs: an out-only arm's run would have started by then.
        assert_eq!(post(&rig, "link", json!({ "channel": "chat" })).0, 200);
        until("ran", || rig.fakes[1].runs.load(Ordering::SeqCst) > 0);
        assert_eq!(rig.fakes[0].runs.load(Ordering::SeqCst), 0);
        assert_eq!(post(&rig, "send", json!({})).0, 400);
        // `pane` is captured, so with no window it is refused, never dropped.
        let (status, refused) = post(&rig, "send", json!({ "text": "hi", "pane": 1 }));
        assert_eq!((status, &refused["error"]), (409, &json!("no_window")));
        assert_eq!(post(&rig, "send", json!({ "pane": "1" })).0, 400);
        assert!(rig.sent.try_recv().is_err());
        assert_eq!(
            post(&rig, "send", json!({ "text": "hi", "channel": "nope" })).0,
            404
        );
    }

    #[test]
    fn a_send_to_every_linked_channel_goes_to_each_at_once_and_answers_in_the_linked_order() {
        let rig = rig(&[("slow", false, None), ("hook", false, None)], no_script);
        post(&rig, "link", json!({ "channel": "slow" }));
        post(&rig, "link", json!({ "channel": "hook" }));
        rig.fakes[0].limit.store(6, Ordering::SeqCst);
        let (release, gate) = tokio::sync::oneshot::channel();
        *rig.fakes[0].send_gate.lock().unwrap() = Some(gate);
        let channels = rig.channels.clone();
        let sending = std::thread::spawn(move || {
            let body = json!({ "text": "aaaa bbbbbb" });
            let request = in_process(
                "POST",
                "/verb/channels/send".into(),
                body.to_string().into_bytes(),
                Scope::Local,
            );
            let reply = channels.route(&request).expect("a channels route");
            (
                reply.status,
                serde_json::from_slice::<Value>(&reply.body).unwrap(),
            )
        });
        let (first, ..) = rig.sent.recv_timeout(HANG).unwrap();
        assert_eq!(first, "hook", "the slow channel held the others back");
        release.send(()).unwrap();
        let (status, sent) = sending.join().unwrap();
        assert_eq!(
            (status, sent),
            (200, json!({ "sent": ["m4", "m6", "m11"] }))
        );

        rig.fakes[0]
            .send_outcomes
            .lock()
            .unwrap()
            .push_back(Err(Failed::Unreached("down".into())));
        let (status, refused) = post(&rig, "send", json!({ "text": "hi" }));
        assert_eq!((status, &refused["sent"]), (502, &json!(["m2"])));
    }

    #[test]
    fn a_changed_row_frames_channels() {
        let rig = rig(&[("chat", true, None)], no_script);
        let mut feed = rig.changes.subscribe();
        let mut framed = || {
            let mut any = false;
            while let Ok(Stamped(_, event)) = feed.try_recv() {
                any |= matches!(event, ModelEvent::Changed { path } if path == "channels");
            }
            any
        };
        let code = post(&rig, "link", json!({ "channel": "chat" })).1["pair"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(framed(), "a link");
        rig.channels.heard("chat", inbound("1", "phone", &code));
        assert!(framed(), "a bound code");
        assert_eq!(post(&rig, "send", json!({ "text": "hi" })).0, 200);
        assert!(framed(), "a send");
        assert_eq!(post(&rig, "unlink", json!({ "channel": "chat" })).0, 200);
        assert!(framed(), "an unlink");
    }

    #[test]
    fn a_pairing_code_binds_once_and_is_consumed() {
        let rig = rig(&[("chat", true, None)], no_script);
        let code = post(&rig, "link", json!({ "channel": "chat" })).1["pair"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(state(&rig, "chat"), "pairing");
        rig.channels
            .heard("chat", inbound("1", "phone", &format!(" {code} ")));
        assert_eq!(
            rig.sent.recv_timeout(HANG).unwrap(),
            ("chat", "phone".into(), LINKED.into())
        );
        assert_eq!(state(&rig, "chat"), "linked");
        let file: Value =
            serde_json::from_slice(&std::fs::read(rig._dir.path().join(FILE)).unwrap()).unwrap();
        assert_eq!(file, json!({ "chat": { "owner": "phone" } }));
        let dropped = rig.channels.dropped.load(Ordering::SeqCst);
        rig.channels.heard("chat", inbound("2", "thief", &code));
        assert_eq!(rig.channels.dropped.load(Ordering::SeqCst), dropped + 1);
        assert!(rig.asked.try_recv().is_err());
        assert_eq!(post(&rig, "unlink", json!({ "channel": "chat" })).0, 200);
        assert_eq!(state(&rig, "chat"), "unlinked");
    }

    #[test]
    fn unlink_ends_the_arms_session_and_a_failure_is_a_502_with_the_channel_unlinked() {
        let rig = rig(&[("chat", true, None)], no_script);
        post(&rig, "link", json!({ "channel": "chat" }));
        assert_eq!(post(&rig, "unlink", json!({ "channel": "chat" })).0, 200);
        assert_eq!(rig.fakes[0].unlinks.load(Ordering::SeqCst), 1);
        *rig.fakes[0].unlink_outcome.lock().unwrap() =
            Some(Failed::Unreached("Chat is unreachable".into()));
        post(&rig, "link", json!({ "channel": "chat" }));
        let (status, body) = post(&rig, "unlink", json!({ "channel": "chat" }));
        assert_eq!(status, 502);
        assert_eq!(body["error"], "channel");
        assert_eq!(state(&rig, "chat"), "unlinked");
    }

    #[test]
    fn an_unlink_whose_file_write_fails_changes_nothing() {
        let rig = rig(&[("keyed", true, None)], no_script);
        let vault = tempfile::tempdir().unwrap();
        let vault = Arc::new(
            taji_secrets::VaultHandle::open(vault.path())
                .and_then(|h| h.unlock(&SecretBytes::from_slice(b"a-test-vault")))
                .unwrap(),
        );
        *rig.vault.lock().unwrap() = Some(vault.clone());
        post(&rig, "link", json!({ "channel": "keyed", "token": "t1" }));
        let file = rig._dir.path().join(FILE);
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        let (status, body) = post(&rig, "unlink", json!({ "channel": "keyed" }));
        assert_eq!((status, &body["error"]), (500, &json!("io")));
        assert_eq!(state(&rig, "keyed"), "pairing");
        assert!(
            rig.channels
                .sealed
                .read(Some(&vault), "keyed")
                .unwrap()
                .is_some(),
            "the secret outlived the failed write"
        );
        assert_eq!(rig.fakes[0].unlinks.load(Ordering::SeqCst), 0);
    }

    /// The code is the sheet's to show: whoever sends it first owns the
    /// channel, so the agent's and the page's rows never carry it.
    #[test]
    fn a_pending_pairing_code_is_served_to_the_local_and_sheet_tokens_alone_until_spent() {
        let rig = rig(&[("chat", true, None)], no_script);
        let pair = |scope| {
            let request = in_process("GET", "/read/channels".into(), Vec::new(), scope);
            let reply = rig.channels.route(&request).expect("the channels read");
            let rows: Vec<Value> = serde_json::from_slice(&reply.body).unwrap();
            rows.into_iter().find(|r| r["id"] == "chat").unwrap()["pair"].clone()
        };
        assert_eq!(pair(Scope::Sheet), Value::Null);
        let code = post(&rig, "link", json!({ "channel": "chat" })).1["pair"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(pair(Scope::Sheet), code);
        assert_eq!(pair(Scope::Local), code);
        assert_eq!(pair(Scope::Agent), Value::Null);
        assert_eq!(pair(Scope::Page), Value::Null);
        assert_eq!(state(&rig, "chat"), "pairing");
        rig.channels.heard("chat", inbound("1", "phone", &code));
        rig.sent.recv_timeout(HANG).unwrap();
        assert_eq!(pair(Scope::Sheet), Value::Null);
    }

    /// The bound owner is served to the local and sheet tokens alone, `null`
    /// when unbound, outbound-only, or read by the agent or page tokens.
    #[test]
    fn a_bound_owner_is_served_to_the_local_and_sheet_tokens_alone() {
        let rig = rig(&[("chat", true, None), ("hook", false, None)], no_script);
        let owner = |id, scope| {
            let request = in_process("GET", "/read/channels".into(), Vec::new(), scope);
            let reply = rig.channels.route(&request).expect("the channels read");
            let rows: Vec<Value> = serde_json::from_slice(&reply.body).unwrap();
            rows.into_iter().find(|r| r["id"] == id).unwrap()["owner"].clone()
        };
        assert_eq!(owner("chat", Scope::Local), Value::Null);
        assert_eq!(owner("chat", Scope::Sheet), Value::Null);
        let code = post(&rig, "link", json!({ "channel": "chat" })).1["pair"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(owner("chat", Scope::Local), Value::Null);
        rig.channels.heard("chat", inbound("1", "phone", &code));
        rig.sent.recv_timeout(HANG).unwrap();
        assert_eq!(owner("chat", Scope::Local), json!("phone"));
        assert_eq!(owner("chat", Scope::Sheet), json!("phone"));
        assert_eq!(owner("chat", Scope::Agent), Value::Null);
        assert_eq!(owner("chat", Scope::Page), Value::Null);

        assert_eq!(post(&rig, "link", json!({ "channel": "hook" })).0, 200);
        assert_eq!(owner("hook", Scope::Local), Value::Null);
        assert_eq!(owner("hook", Scope::Sheet), Value::Null);

        assert_eq!(post(&rig, "unlink", json!({ "channel": "chat" })).0, 200);
        assert_eq!(owner("chat", Scope::Local), Value::Null);
    }

    /// A stranger who can message the bot cannot spend the owner's code by
    /// flooding it: it is eight letters, unguessable in its ten minutes.
    #[test]
    fn a_strangers_messages_never_void_the_pending_code() {
        let rig = rig(&[("chat", true, None)], no_script);
        let code = post(&rig, "link", json!({ "channel": "chat" })).1["pair"]
            .as_str()
            .unwrap()
            .to_string();
        for n in 0..20 {
            rig.channels
                .heard("chat", inbound(&format!("s{n}"), "stranger", "aaaaaaaa"));
        }
        assert_eq!(rig.channels.dropped.load(Ordering::SeqCst), 20);
        rig.channels.heard("chat", inbound("1", "phone", &code));
        assert_eq!(
            rig.sent.recv_timeout(HANG).unwrap(),
            ("chat", "phone".into(), LINKED.into())
        );
        assert_eq!(state(&rig, "chat"), "linked");
    }

    #[test]
    fn a_card_is_answered_by_its_token_and_an_unknown_one_is_no_such_request() {
        let rig = rig(&[("chat", true, Some("me"))], a_card);
        post(&rig, "link", json!({ "channel": "chat" }));
        rig.channels
            .heard("chat", inbound("1", "me", "list the files"));
        rig.asked.recv_timeout(HANG).unwrap();
        let (_, _, card) = rig.sent.recv_timeout(HANG).unwrap();
        let t = token(&card);
        assert_eq!(
            card,
            format!(
                "Allow `Bash`?\ncommand: `ls`\ndescription: `List`\nReply `yes {t}`, `always {t}` or `no {t}`"
            )
        );
        {
            let frames = rig.fakes[0].frames.lock().unwrap();
            assert_eq!(frames.len(), 1);
            let (_, frame) = &frames[0];
            assert_eq!(frame.title, "Allow `Bash`?");
            assert_eq!(frame.body, "command: `ls`\ndescription: `List`");
            let got: Vec<(&str, &str, taji_plugin::channel::Tone)> = frame
                .replies
                .iter()
                .map(|r| (r.label.as_str(), r.text.as_str(), r.tone))
                .collect();
            assert_eq!(
                got,
                [
                    ("Yes", format!("yes {t}").as_str(), Tone::Yes),
                    ("Always", format!("always {t}").as_str(), Tone::Plain),
                    ("No", format!("no {t}").as_str(), Tone::No),
                ]
            );
        }
        rig.channels.heard("chat", inbound("2", "me", "nope zzzzz"));
        assert_eq!(rig.asked.recv_timeout(HANG).unwrap(), "nope zzzzz");
        rig.sent.recv_timeout(HANG).unwrap();
        let unknown = if t == "zzzzz" { "yyyyy" } else { "zzzzz" };
        rig.channels
            .heard("chat", inbound("3", "me", &format!("no {unknown}")));
        assert_eq!(rig.sent.recv_timeout(HANG).unwrap().2, NO_SUCH);
        rig.channels.heard(
            "chat",
            inbound("4", "me", &format!("  ALWAYS {} ", t.to_uppercase())),
        );
        assert_eq!(
            rig.picked.recv_timeout(HANG).unwrap()["option"],
            "allow_always-id"
        );
        rig.channels
            .heard("chat", inbound("5", "me", &format!("yes {t}")));
        assert_eq!(rig.sent.recv_timeout(HANG).unwrap().2, NO_SUCH);
        let mut late = inbound("6", "me", "still there?");
        late.at_utc -= 3600;
        rig.channels.heard("chat", late.clone());
        assert_eq!(rig.sent.recv_timeout(HANG).unwrap().2, LATE);
        rig.channels.heard("chat", late);
        let cmd = "x".repeat(100);
        let pick = |kind: &str| Pick {
            kind: kind.into(),
            option: format!("{kind}-id"),
        };
        rig.open.lock().unwrap()[0]
            .send(Said::Card {
                session: "s1".into(),
                request: "r2".into(),
                title: "Bash".into(),
                input: json!({ "command": cmd }),
                acts: Value::Null,
                picks: vec![
                    pick("allow_once"),
                    pick("allow_always"),
                    pick("reject_once"),
                ],
            })
            .unwrap();
        let (_, _, long_card) = rig.sent.recv_timeout(HANG).unwrap();
        let t2 = token(&long_card);
        assert_eq!(
            long_card,
            format!(
                "Allow `Bash`?\ncommand:\n```\n{cmd}\n```\nReply `yes {t2}`, `always {t2}` or `no {t2}`"
            )
        );
        {
            let frames = rig.fakes[0].frames.lock().unwrap();
            let (_, frame) = frames.last().unwrap();
            assert_eq!(frame.title, "Allow `Bash`?");
            assert_eq!(frame.body, format!("command:\n```\n{cmd}\n```"));
            let got: Vec<(&str, &str, taji_plugin::channel::Tone)> = frame
                .replies
                .iter()
                .map(|r| (r.label.as_str(), r.text.as_str(), r.tone))
                .collect();
            assert_eq!(
                got,
                [
                    ("Yes", format!("yes {t2}").as_str(), Tone::Yes),
                    ("Always", format!("always {t2}").as_str(), Tone::Plain),
                    ("No", format!("no {t2}").as_str(), Tone::No),
                ]
            );
        }
        rig.channels
            .heard("chat", inbound("7", "me", &format!("yes {t2}")));
        assert_eq!(
            rig.picked.recv_timeout(HANG).unwrap(),
            json!({ "session": "s1", "request": "r2", "option": "allow_once-id" })
        );
        // Allowed once its order's session has ended, it says so.
        rig.open.lock().unwrap()[0]
            .send(Said::Card {
                session: "s1".into(),
                request: "late".into(),
                title: "order".into(),
                input: json!({}),
                acts: Value::Null,
                picks: vec![pick("allow_once"), pick("reject_once")],
            })
            .unwrap();
        let t3 = token(&rig.sent.recv_timeout(HANG).unwrap().2);
        rig.channels
            .heard("chat", inbound("8", "me", &format!("yes {t3}")));
        assert_eq!(
            rig.sent.recv_timeout(HANG).unwrap().2,
            "Regular hours ended"
        );
        rig.picked.recv_timeout(HANG).unwrap();
        assert!(rig.asked.try_recv().is_err());
        assert!(rig.picked.try_recv().is_err());
    }

    /// A plan card's allow_always options switch the chat's mode, which the
    /// phone cannot name: it offers building with edits approved by hand, or no.
    #[test]
    fn an_exit_plan_mode_card_never_offers_always() {
        let rig = rig(&[("chat", true, Some("me"))], a_plan_card);
        post(&rig, "link", json!({ "channel": "chat" }));
        rig.channels.heard("chat", inbound("1", "me", "plan it"));
        rig.asked.recv_timeout(HANG).unwrap();
        let (_, _, card) = rig.sent.recv_timeout(HANG).unwrap();
        let t = token(&card);
        assert!(
            card.ends_with(&format!("Reply `yes {t}` or `no {t}`")),
            "{card}"
        );
        let labels: Vec<String> = rig.fakes[0].frames.lock().unwrap()[0]
            .1
            .replies
            .iter()
            .map(|r| r.label.clone())
            .collect();
        assert_eq!(labels, ["Yes", "No"]);
        rig.channels
            .heard("chat", inbound("2", "me", &format!("always {t}")));
        assert_eq!(rig.sent.recv_timeout(HANG).unwrap().2, NO_SUCH);
        assert!(rig.picked.try_recv().is_err());
    }

    #[test]
    fn a_card_formats_acts_bounds_and_unmapped_picks() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        let pick = |kind: &str| Pick {
            kind: kind.into(),
            option: format!("{kind}-id"),
        };
        let long_name = "t".repeat(120);
        let long_val = "a".repeat(DETAIL_CHARS + 50);
        let (text, frame) = rig.channels.card(
            "chat",
            1,
            "s1".into(),
            "r1".into(),
            &long_name,
            &json!({
                "a": long_val,
                "b": "b".repeat(500),
                "c": "c".repeat(500),
                "d": "skipped",
            }),
            &json!({ "stage": "Live", "account": "taji_sim" }),
            vec![pick("allow_once"), pick("reject_once")],
        );
        let t = token(&text);
        assert_eq!(frame.title, format!("Allow `{}`?", "t".repeat(100)));
        assert!(frame.body.starts_with("**Live** on `taji_sim`\n"));
        assert!(
            frame
                .body
                .contains(&format!("{}…", "a".repeat(DETAIL_CHARS - 1)))
        );
        assert!(
            frame
                .body
                .ends_with("\n…\nToo long to show here: open Taji to allow it.")
        );
        assert!(!frame.body.contains("skipped"));
        assert!(text.ends_with(&format!("Reply `no {t}`")));
        assert_eq!(frame.replies.len(), 1);
        assert_eq!(rig.channels.held().cards[&t].picks.len(), 1);

        for (name, input) in [
            (long_name.as_str(), json!({})),
            ("Bash", json!({ "command": long_val })),
            ("Bash", json!(long_val)),
        ] {
            let picks = vec![
                pick("allow_once"),
                pick("allow_always"),
                pick("reject_once"),
            ];
            let (_, cut) = rig.channels.card(
                "chat",
                1,
                "s1".into(),
                "r3".into(),
                name,
                &input,
                &Value::Null,
                picks,
            );
            let labels: Vec<_> = cut.replies.iter().map(|r| r.label.as_str()).collect();
            assert_eq!(labels, ["No"], "{name}");
        }

        let (plan_text, plan_frame) = rig.channels.card(
            "chat",
            1,
            "s1".into(),
            "r2".into(),
            "ExitPlanMode",
            &json!([1, 2]),
            &Value::Null,
            vec![pick("plan")],
        );
        assert!(plan_frame.replies.is_empty());
        assert_eq!(plan_frame.body, "```\n[1,2]\n```\nOpen Taji to answer.");
        assert_eq!(
            plan_text,
            "Allow `ExitPlanMode`?\n```\n[1,2]\n```\nOpen Taji to answer."
        );
    }

    #[test]
    fn an_alert_note_goes_to_every_linked_channel() {
        let rig = rig(
            &[
                ("hook", false, None),
                ("chat", true, Some("me")),
                ("idle", true, None),
            ],
            no_script,
        );
        post(&rig, "link", json!({ "channel": "hook" }));
        post(&rig, "link", json!({ "channel": "chat" }));
        rig.notes
            .lock()
            .unwrap()
            .push(json!({ "at_utc": 100, "author": "watch:w1", "text": "old" }));
        rig.channels.start();
        while rig.reads.recv_timeout(HANG).unwrap() != "/read/desk/d1/notes" {}
        rig.notes.lock().unwrap().extend([
            json!({ "at_utc": 200, "author": "watch:w1", "text": "AAPL crossed 200" }),
            json!({ "at_utc": 250, "author": "claude-code", "text": "a thought" }),
            json!({ "at_utc": 300, "author": "watch:w2", "text": "muted" }),
        ]);
        rig.changes.send(ModelEvent::Changed {
            path: "desk/d1/notes".into(),
        });
        let mut got = vec![
            rig.sent.recv_timeout(HANG).unwrap(),
            rig.sent.recv_timeout(HANG).unwrap(),
        ];
        got.sort();
        assert_eq!(
            got,
            [
                ("chat", "me".into(), "AAPL crossed 200".into()),
                ("hook", String::new(), "AAPL crossed 200".into())
            ]
        );
        rig.changes.send(ModelEvent::Changed {
            path: "desk/d1/notes".into(),
        });
        // A later note, told next: a second send of the first would arrive before it.
        rig.notes
            .lock()
            .unwrap()
            .push(json!({ "at_utc": 400, "author": "watch:w1", "text": "AAPL crossed 210" }));
        rig.changes.send(ModelEvent::Changed {
            path: "desk/d1/notes".into(),
        });
        let mut next = vec![
            rig.sent.recv_timeout(HANG).unwrap(),
            rig.sent.recv_timeout(HANG).unwrap(),
        ];
        next.sort();
        assert_eq!(
            next,
            [
                ("chat", "me".into(), "AAPL crossed 210".into()),
                ("hook", String::new(), "AAPL crossed 210".into())
            ]
        );
    }

    #[test]
    fn a_slow_channel_does_not_hold_an_alert_to_the_next() {
        let rig = rig(
            &[("slow", false, None), ("chat", true, Some("me"))],
            no_script,
        );
        post(&rig, "link", json!({ "channel": "slow" }));
        let (_release, gate) = tokio::sync::oneshot::channel();
        *rig.fakes[0].frame_gate.lock().unwrap() = Some(gate);
        told(
            &rig,
            vec![json!({ "at_utc": 200, "author": "watch:w1", "text": "AAPL crossed 200" })],
        );
        let (id, ..) = rig.sent.recv_timeout(HANG).unwrap();
        assert_eq!(id, "chat");
    }

    #[test]
    fn a_send_is_rendered_in_the_arms_markup_and_cut_at_a_line() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        post(&rig, "link", json!({ "channel": "chat" }));
        *rig.fakes[0].markup.lock().unwrap() = Markup::Discord;
        rig.fakes[0].limit.store(14, Ordering::SeqCst);
        let (status, sent) = post(&rig, "send", json!({ "text": "**aaaa bbbb**\ncccc dddd" }));
        assert_eq!(status, 200);
        assert_eq!(sent["sent"].as_array().unwrap().len(), 2);
        let texts: Vec<String> = rig.sent.try_iter().map(|(_, _, text)| text).collect();
        assert_eq!(texts, ["**aaaa bbbb**", "cccc dddd"]);
        let (_, sent) = post(&rig, "send", json!({ "text": "" }));
        assert_eq!(sent, json!({ "sent": ["m0"] }));
    }

    /// The alerts' rig: `chat` linked, desk `d1` read once, then `notes` added and told.
    fn told(rig: &Rig, notes: Vec<Value>) {
        post(rig, "link", json!({ "channel": "chat" }));
        rig.channels.start();
        while rig.reads.recv_timeout(HANG).unwrap() != "/read/desk/d1/notes" {}
        rig.notes.lock().unwrap().extend(notes);
        rig.changes.send(ModelEvent::Changed {
            path: "desk/d1/notes".into(),
        });
    }

    #[test]
    fn an_alert_is_framed_as_its_sentence_over_its_name() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        told(
            &rig,
            vec![
                json!({ "at_utc": 200, "author": "watch:w1", "text": "AAPL crossed 200" }),
                json!({ "at_utc": 400, "author": "watch:w3", "text": "Time alert: 09:35 ET" }),
            ],
        );
        rig.sent.recv_timeout(HANG).unwrap();
        rig.sent.recv_timeout(HANG).unwrap();
        let frames = rig.fakes[0].frames.lock().unwrap();
        let got: Vec<(&str, &str, &str, usize)> = frames
            .iter()
            .map(|(text, f)| {
                (
                    text.as_str(),
                    f.title.as_str(),
                    f.body.as_str(),
                    f.replies.len(),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("AAPL crossed 200", "AAPL crossed 200", "AAPL dip", 0),
                ("Time alert: 09:35 ET", "Time alert: 09:35 ET", "", 0)
            ]
        );
    }

    #[test]
    fn a_message_in_pieces_goes_unframed() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        rig.fakes[0].limit.store(10, Ordering::SeqCst);
        told(
            &rig,
            vec![json!({ "at_utc": 200, "author": "watch:w1", "text": "aaaa bbbb cccc dddd" })],
        );
        let pieces = [
            rig.sent.recv_timeout(HANG).unwrap().2,
            rig.sent.recv_timeout(HANG).unwrap().2,
        ];
        assert_eq!(pieces, ["aaaa bbbb", "cccc dddd"]);
        assert!(rig.fakes[0].frames.lock().unwrap().is_empty());
    }

    #[test]
    fn a_relink_stops_the_run_before_it_links() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        let fake = &rig.fakes[0];
        let running = |n: usize| {
            until(&format!("{n} running"), || {
                fake.live.load(Ordering::SeqCst) == n
            });
        };
        assert_eq!(post(&rig, "link", json!({ "channel": "chat" })).0, 200);
        running(1);
        assert_eq!(post(&rig, "link", json!({ "channel": "chat" })).0, 200);
        running(1);
        assert_eq!(*fake.live_at_link.lock().unwrap(), [0, 0]);
        assert_eq!(fake.runs.load(Ordering::SeqCst), 2);
        assert_eq!(post(&rig, "unlink", json!({ "channel": "chat" })).0, 200);
        assert_eq!(fake.live.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn an_unlink_ends_the_run_then_asks_the_arm_to_unlink() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        let fake = &rig.fakes[0];
        assert_eq!(post(&rig, "link", json!({ "channel": "chat" })).0, 200);
        until("running", || fake.live.load(Ordering::SeqCst) == 1);
        assert_eq!(post(&rig, "unlink", json!({ "channel": "chat" })).0, 200);
        assert_eq!(*fake.live_at_unlink.lock().unwrap(), [0]);
    }

    #[test]
    fn a_keyed_arm_links_only_with_its_fields_and_an_open_vault() {
        let rig = rig(&[("keyed", true, None)], no_script);
        let error = |body: Value| post(&rig, "link", body).1["error"].clone();
        assert_eq!(error(json!({ "channel": "nope" })), "no_channel");
        assert_eq!(
            error(json!({ "channel": "keyed", "token": "x", "more": "y" })),
            "fields"
        );
        // A member that is no string is the body's type's refusal.
        assert_eq!(
            error(json!({ "channel": "keyed", "fields": { "token": "x" } })),
            "bad_ask"
        );
        assert_eq!(error(json!({ "channel": "keyed", "token": 5 })), "bad_ask");
        assert_eq!(
            error(json!({ "channel": "keyed", "token": "x" })),
            "vault_locked"
        );
        assert_eq!(error(json!({ "channel": "keyed" })), "vault_locked");
        assert_eq!(state(&rig, "keyed"), "unlinked");
        assert_eq!(
            card_reply(" Y abcde "),
            Some(("allow_once", "abcde".into()))
        );
        assert_eq!(card_reply("yes abcle"), None);
        assert_eq!(card_reply("yes abcde now"), None);
    }

    /// A form short of a field names each one missing by its label, and `field` is the first of them; a key it does
    /// not take is named too.
    #[test]
    fn a_short_link_names_the_field_it_lacks() {
        let rig = rig(
            &[("keyed", true, None), ("two_keyed", true, None)],
            no_script,
        );
        let vault = tempfile::tempdir().unwrap();
        *rig.vault.lock().unwrap() = Some(Arc::new(
            taji_secrets::VaultHandle::open(vault.path())
                .and_then(|h| h.unlock(&SecretBytes::from_slice(b"a-test-vault")))
                .unwrap(),
        ));
        for (body, reason, field) in [
            (
                json!({ "channel": "keyed" }),
                "Fake needs a bot token",
                json!("token"),
            ),
            (
                json!({ "channel": "two_keyed" }),
                "Fake needs an app-level token and a URL",
                json!("app_token"),
            ),
            (
                json!({ "channel": "two_keyed", "app_token": "x", "url": "" }),
                "Fake needs a URL",
                json!("url"),
            ),
            (
                json!({ "channel": "keyed", "token": "x", "more": "y" }),
                "Fake takes no `more`; it takes `token`",
                Value::Null,
            ),
        ] {
            let (status, answer) = post(&rig, "link", body);
            assert_eq!(
                (status, &answer["error"]),
                (400, &json!("fields")),
                "{answer}"
            );
            assert_eq!(
                (&answer["reason"], &answer["field"]),
                (&json!(reason), &field)
            );
        }
    }

    #[test]
    fn an_empty_link_pairs_again_off_the_sealed_record() {
        let rig = rig(&[("keyed", true, None)], no_script);
        let vault = tempfile::tempdir().unwrap();
        *rig.vault.lock().unwrap() = Some(Arc::new(
            taji_secrets::VaultHandle::open(vault.path())
                .and_then(|h| h.unlock(&SecretBytes::from_slice(b"a-test-vault")))
                .unwrap(),
        ));
        let (status, body) = post(&rig, "link", json!({ "channel": "keyed" }));
        assert_eq!((status, &body["error"]), (400, &json!("fields")));
        let (status, first) = post(&rig, "link", json!({ "channel": "keyed", "token": "t1" }));
        assert_eq!(status, 200);
        for body in [
            json!({ "channel": "keyed" }),
            json!({ "channel": "keyed", "token": "" }),
        ] {
            let (status, again) = post(&rig, "link", body);
            assert_eq!(status, 200);
            assert_ne!(again["pair"], first["pair"]);
            assert_eq!(again["pair"].as_str().map(str::len), Some(CODE_LEN));
        }
        let seen = rig.fakes[0].linked_with.lock().unwrap();
        assert_eq!(seen.len(), 3);
        assert!(seen.iter().all(|s| s["token"] == "t1"));
    }

    #[test]
    fn a_form_aside_is_admitted_handed_to_link_and_never_sealed() {
        let rig = rig(&[("keyed", true, None)], no_script);
        let vault = tempfile::tempdir().unwrap();
        *rig.vault.lock().unwrap() = Some(Arc::new(
            taji_secrets::VaultHandle::open(vault.path())
                .and_then(|h| h.unlock(&SecretBytes::from_slice(b"a-test-vault")))
                .unwrap(),
        ));
        let (status, _) = post(
            &rig,
            "link",
            json!({ "channel": "keyed", "token": "t1", "phone": "15550000123" }),
        );
        assert_eq!(status, 200);
        // A blank aside is none, and a stray key or a non-string aside is still refused.
        let (status, _) = post(&rig, "link", json!({ "channel": "keyed", "phone": "" }));
        assert_eq!(status, 200, "pair again, nothing typed aside");
        for (bad, said) in [
            (
                json!({ "channel": "keyed", "token": "t1", "phone": 5 }),
                "bad_ask",
            ),
            (
                json!({ "channel": "keyed", "token": "t1", "nope": "x" }),
                "fields",
            ),
        ] {
            assert_eq!(post(&rig, "link", bad).1["error"], said);
        }
        let seen = rig.fakes[0].linked_with.lock().unwrap();
        assert_eq!(seen[0]["phone"], "15550000123");
        assert_eq!(seen[0]["token"], "t1");
        assert_eq!(
            seen[1].get("phone"),
            None,
            "the sealed record held no number"
        );
        assert_eq!(seen[1]["token"], "t1");
    }

    #[test]
    fn a_pending_link_serves_and_frames_its_code_until_it_settles() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        let mut feed = rig.changes.subscribe();
        let (gate_tx, gate_rx) = tokio::sync::oneshot::channel();
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec!["scan".into()],
            qrs: vec!["qr-1".into()],
            codes: vec!["ABCD-1234".into(), "WXYZ-5678".into()],
            gate: Some(gate_rx),
            outcome: Ok(()),
        });
        let (worker, done_rx) = spawn_link(&rig, "chat");
        until("saw the newest code", || {
            row(&rig, "chat")["code"] == "WXYZ-5678"
        });
        assert_eq!(
            row(&rig, "chat")["qr"],
            "qr-1",
            "a code lives beside the QR"
        );
        let mut framed = false;
        while let Ok(Stamped(_, event)) = feed.try_recv() {
            framed |= matches!(event, ModelEvent::Changed { path } if path == "channels");
        }
        assert!(framed, "a code frames channels");
        gate_tx.send(()).unwrap();
        assert_eq!(done_rx.recv_timeout(HANG).unwrap().0, 200);
        worker.join().unwrap();
        assert!(row(&rig, "chat")["code"].is_null(), "settled: no code");

        // A link that fails drops its code too.
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec![],
            qrs: vec![],
            codes: vec!["LAST-0000".into()],
            gate: None,
            outcome: Err(Failed::Word("no_scan".into())),
        });
        let (worker, done_rx) = spawn_link(&rig, "chat");
        assert_eq!(done_rx.recv_timeout(HANG).unwrap().0, 502);
        worker.join().unwrap();
        assert!(row(&rig, "chat")["code"].is_null(), "failed: no code");
    }

    fn event(kind: &str, account: Value, fields: Value) -> Value {
        let mut row = json!({
            "seq": 0, "at_utc": 0, "kind": kind, "account": account, "title": null,
            "words": null, "order": null, "side": null, "qty": null, "price": null,
            "who": null, "approval": null, "node": null, "venue": null,
        });
        for (k, v) in fields.as_object().unwrap() {
            row[k] = v.clone();
        }
        row
    }

    fn account_row(live: bool) -> Value {
        json!({ "id": "a", "alias": "Main", "brokerage": "alpaca", "tail": "0000", "live": live })
    }

    fn message(row: &Value) -> (String, String) {
        let frame = super::told(row, &json!({ "accounts": [] }), 0).expect("a told kind");
        assert!(frame.replies.is_empty());
        (frame.title, frame.body)
    }

    #[test]
    fn each_event_kind_is_told_as_the_table_says() {
        let fill = json!({ "title": "Market order executed on AAPL", "side": "buy",
            "qty": "10", "price": "191.40", "who": "agent" });
        for kind in ["filled", "exit_fired"] {
            let mut fields = fill.clone();
            fields["title"] = json!(format!("{kind} on AAPL"));
            for (live, stage) in [(false, "Paper"), (true, "Live")] {
                let row = event(kind, account_row(live), fields.clone());
                assert_eq!(
                    message(&row),
                    (
                        format!("{stage}: {kind} on AAPL, Buy 10 at 191.4"),
                        "Main ····0000, by agent".to_string()
                    )
                );
            }
        }
        let rejected = |live| {
            event(
                "rejected",
                account_row(live),
                json!({ "title": "Order rejected", "side": "sell", "qty": "2.50",
                    "who": "you", "words": "insufficient buying power" }),
            )
        };
        assert_eq!(
            message(&rejected(true)),
            (
                "Live: Order rejected, Sell 2.5".into(),
                "Main ····0000, by you, insufficient buying power".into()
            )
        );
        assert_eq!(
            message(&rejected(false)).0,
            "Paper: Order rejected, Sell 2.5"
        );
        let parked = event(
            "parked",
            account_row(true),
            json!({ "title": "Buy 1 AAPL" }),
        );
        assert_eq!(
            message(&parked),
            (
                "Live: approval needed, Buy 1 AAPL".into(),
                "Main ····0000. Open Taji's window to approve or decline.".into()
            )
        );
    }

    /// A plugin's row reaches no channel, a notice or not: its notice is the window's alone.
    #[test]
    fn a_plugin_row_is_never_told() {
        let row = |plugin: Value, notice: bool| {
            event(
                "plugin",
                account_row(true),
                json!({ "title": "approval needed, Buy 100 TSLA", "words": "daily loss",
                    "plugin": plugin, "notice": notice }),
            )
        };
        let untold = [
            row(json!("taji-gex"), true),
            row(json!("taji-gex"), false),
            row(Value::Null, true),
        ];
        for row in untold {
            assert!(
                super::told(&row, &json!({ "accounts": [] }), 0).is_none(),
                "{row}"
            );
        }
    }

    /// A strategy's hold names its positions and working orders: no chat
    /// account hears it, only Taji's own clients reading the events log.
    #[test]
    fn a_strategy_held_row_is_never_told() {
        let row = event(
            "strategy_held",
            account_row(false),
            json!({ "title": "desk/echo/buyer held", "words": "crashed: it exited five times in ten minutes",
                "strategy": { "key": "desk/echo/buyer", "holder": "kernel", "conditions": ["crashed"],
                    "positions": [{ "symbol": "SPY", "qty": "1" }], "working": [] } }),
        );
        assert!(super::told(&row, &json!({ "accounts": [] }), 0).is_none());
    }

    #[test]
    fn a_draft_sent_by_you_says_who_sent_it() {
        let row = event(
            "filled",
            account_row(false),
            json!({ "title": "Market order executed on AAPL", "who": "agent", "sent_by": "you" }),
        );
        assert_eq!(
            message(&row).1,
            "Main ····0000, by agent, sent by you".to_string()
        );
    }

    #[test]
    fn a_relink_names_its_venue_date_and_accounts() {
        let link = json!({ "accounts": [
            { "id": "schwab_live_0000", "alias": "Main", "brokerage": "schwab", "tail": "0000", "live": true },
            { "id": "schwab_paper_0000", "alias": "", "brokerage": "schwab", "tail": "0000", "live": false },
            { "id": "alpaca_paper_0000", "alias": "Other", "brokerage": "alpaca", "tail": "0000", "live": false },
            { "id": "taji_sim", "alias": "sim", "brokerage": "sim", "tail": "", "live": false },
        ] });
        let row = |at| {
            event(
                "relink",
                Value::Null,
                json!({ "venue": "schwab", "title": "Schwab sign-in expires", "at_utc": at }),
            )
        };
        let now = 4_102_444_800_i64;
        let coming = super::told(&row(now + 3600 * 5 + 99), &link, now).unwrap();
        assert_eq!(coming.title, "Schwab sign-in expires 2100-01-01 05:00 UTC");
        assert_eq!(
            coming.body,
            "Main ····0000 (Live), schwab ····0000 (Paper). Sign in again: taji link schwab."
        );
        for at in [now, now - 1] {
            assert_eq!(
                super::told(&row(at), &link, now).unwrap().title,
                "Schwab sign-in has expired"
            );
        }
    }

    #[test]
    fn an_account_with_no_alias_names_its_brokerage_then_tail_and_a_placed_row_is_not_told() {
        let bare = json!({ "alias": "", "brokerage": "alpaca", "tail": "0000", "live": false });
        let row = event("filled", bare, json!({ "title": "Filled", "qty": "1" }));
        assert_eq!(
            message(&row),
            ("Paper: Filled, 1".into(), "alpaca ····0000".into())
        );
        let sim = json!({ "alias": "sim", "brokerage": "sim", "tail": "", "live": false });
        assert_eq!(
            message(&event("filled", sim, json!({ "title": "Filled" }))).1,
            "sim"
        );
        let defaulted = json!({ "alias": "Alpaca paper ····0000", "brokerage": "alpaca", "tail": "0000", "live": false });
        assert_eq!(
            message(&event("filled", defaulted, json!({ "title": "Filled" }))).1,
            "Alpaca paper ····0000"
        );
        for kind in [
            "placed",
            "modified",
            "cancelled",
            "refused",
            "partial",
            "trading_halted",
        ] {
            assert!(
                super::told(&event(kind, account_row(false), json!({})), &Value::Null, 0).is_none()
            );
        }
    }

    #[test]
    fn a_changed_events_frame_reaches_every_linked_channel_once() {
        let rig = rig(
            &[
                ("hook", false, None),
                ("chat", true, Some("me")),
                ("idle", true, None),
            ],
            no_script,
        );
        post(&rig, "link", json!({ "channel": "hook" }));
        post(&rig, "link", json!({ "channel": "chat" }));
        rig.channels.start();
        while rig.reads.recv_timeout(HANG).unwrap() != "/read/desk/d1/notes" {}
        let mut fill = event(
            "filled",
            account_row(false),
            json!({ "title": "Market order executed on AAPL", "side": "buy", "qty": "1",
                "price": "190.00", "who": "you" }),
        );
        fill["seq"] = json!(1001);
        let mut placed = event("placed", account_row(false), json!({ "title": "Placed" }));
        placed["seq"] = json!(1002);
        rig.events.lock().unwrap().extend([fill, placed]);
        rig.changes.send(ModelEvent::Changed {
            path: "events".into(),
        });
        let text = "Paper: Market order executed on AAPL, Buy 1 at 190\nMain ····0000, by you";
        let mut got = vec![
            rig.sent.recv_timeout(HANG).unwrap(),
            rig.sent.recv_timeout(HANG).unwrap(),
        ];
        got.sort();
        assert_eq!(
            got,
            [
                ("chat", "me".into(), text.into()),
                ("hook", String::new(), text.into())
            ]
        );
        rig.changes.send(ModelEvent::Changed {
            path: "events".into(),
        });
        // A later fill, told next: a second send of the first would arrive before it.
        let mut later = event(
            "filled",
            account_row(false),
            json!({ "title": "Market order executed on AAPL", "side": "buy", "qty": "2",
                "price": "190.00", "who": "you" }),
        );
        later["seq"] = json!(1003);
        rig.events.lock().unwrap().push(later);
        rig.changes.send(ModelEvent::Changed {
            path: "events".into(),
        });
        let text = "Paper: Market order executed on AAPL, Buy 2 at 190\nMain ····0000, by you";
        let mut next = vec![
            rig.sent.recv_timeout(HANG).unwrap(),
            rig.sent.recv_timeout(HANG).unwrap(),
        ];
        next.sort();
        assert_eq!(
            next,
            [
                ("chat", "me".into(), text.into()),
                ("hook", String::new(), text.into())
            ]
        );
    }

    #[test]
    fn an_events_row_standing_at_start_is_told_once() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        post(&rig, "link", json!({ "channel": "chat" }));
        let notice = |title: &str| event("rejected", Value::Null, json!({ "title": title }));
        let mut first = notice("Buy 1 AAPL");
        first["seq"] = json!(1001);
        rig.events.lock().unwrap().push(first);
        rig.channels.start();
        let got = rig.sent.recv_timeout(HANG).unwrap();
        assert!(got.2.contains("Buy 1 AAPL"), "{got:?}");
        rig.changes.send(ModelEvent::Changed {
            path: "events".into(),
        });
        // A later row, told next: a second send of the first would arrive before it.
        let mut later = notice("Sell 2 MSFT");
        later["seq"] = json!(1002);
        rig.events.lock().unwrap().push(later);
        rig.changes.send(ModelEvent::Changed {
            path: "events".into(),
        });
        let got = rig.sent.recv_timeout(HANG).unwrap();
        assert!(got.2.contains("Sell 2 MSFT"), "{got:?}");
    }

    fn spawn_link(
        rig: &Rig,
        channel: &str,
    ) -> (std::thread::JoinHandle<()>, mpsc::Receiver<(u16, Value)>) {
        spawn_post(rig, "link", channel)
    }

    fn spawn_post(
        rig: &Rig,
        verb: &str,
        channel: &str,
    ) -> (std::thread::JoinHandle<()>, mpsc::Receiver<(u16, Value)>) {
        let channels = rig.channels.clone();
        let body = json!({ "channel": channel }).to_string().into_bytes();
        let path = format!("/verb/channels/{verb}");
        let (done_tx, done_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let req = in_process("POST", path, body, Scope::Local);
            let reply = channels.route(&req).expect("a channels route");
            held(&req.path, &String::from_utf8_lossy(&req.body), &reply);
            let _ = done_tx.send((
                reply.status,
                serde_json::from_slice::<Value>(&reply.body).unwrap_or_default(),
            ));
        });
        (worker, done_rx)
    }

    fn wait_qr(rig: &Rig, id: &str, qr: &str) {
        until(&format!("saw pending {qr}"), || row(rig, id)["qr"] == qr);
    }

    #[test]
    fn a_pending_link_serves_and_frames_its_qr_until_it_settles() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        let mut feed = rig.changes.subscribe();
        let mut framed = || {
            let mut any = false;
            while let Ok(Stamped(_, event)) = feed.try_recv() {
                any |= matches!(event, ModelEvent::Changed { path } if path == "channels");
            }
            any
        };
        let (gate_tx, gate_rx) = tokio::sync::oneshot::channel();
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec!["scan".into()],
            qrs: vec!["qr-1".into(), "qr-2".into()],
            codes: vec![],
            gate: Some(gate_rx),
            outcome: Ok(()),
        });
        let (worker, done_rx) = spawn_link(&rig, "chat");
        let mut saw_frame = false;
        until("saw pending qr-2", || {
            saw_frame |= framed();
            saw_frame && row(&rig, "chat")["qr"] == "qr-2"
        });
        assert_eq!(row(&rig, "chat")["state"], "unlinked");
        assert_eq!(row(&rig, "chat")["qr"], "qr-2");
        gate_tx.send(()).unwrap();
        let (status, body) = done_rx.recv_timeout(HANG).unwrap();
        worker.join().unwrap();
        assert_eq!(status, 200);
        assert_eq!(body["channel"], "chat");
        assert_eq!(row(&rig, "chat")["state"], "linked");
        assert!(row(&rig, "chat")["qr"].is_null());
        assert!(framed(), "channels framed when settled");

        // An arm that emits a QR then fails clears `qr` and frames `channels`.
        let (err_tx, err_rx) = tokio::sync::oneshot::channel();
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec!["scan".into()],
            qrs: vec!["qr-3".into()],
            codes: vec![],
            gate: Some(err_rx),
            outcome: Err(Failed::Refused("No phone scanned the QR.".into())),
        });
        let (worker, done_rx) = spawn_link(&rig, "chat");
        wait_qr(&rig, "chat", "qr-3");
        let _ = framed();
        err_tx.send(()).unwrap();
        let (status, body) = done_rx.recv_timeout(HANG).unwrap();
        worker.join().unwrap();
        assert_eq!(status, 502);
        assert_eq!(body["reason"], "No phone scanned the QR.");
        assert!(row(&rig, "chat")["qr"].is_null());
        assert!(framed(), "channels framed when qr cleared on failure");
    }

    /// A link asked while an unlink is ending the arm's session starts once it
    /// ended, so the unlink cannot end the new link's.
    #[test]
    fn a_link_waits_for_an_unlink_to_end_the_session() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        let (release, gate) = tokio::sync::oneshot::channel();
        *rig.fakes[0].unlink_gate.lock().unwrap() = Some(gate);
        let (unlinker, unlinked) = spawn_post(&rig, "unlink", "chat");
        until("the unlink reached the arm", || {
            rig.fakes[0].unlinks.load(Ordering::SeqCst) > 0
        });
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec![],
            qrs: vec![],
            codes: vec![],
            gate: None,
            outcome: Ok(()),
        });
        let (linker, linked) = spawn_link(&rig, "chat");
        until("the link waits its turn", || {
            rig.channels.waiting.load(Ordering::SeqCst) == 1
        });
        assert!(rig.fakes[0].linked_with.lock().unwrap().is_empty());
        release.send(()).unwrap();
        assert_eq!(unlinked.recv_timeout(HANG).unwrap().0, 200);
        assert_eq!(linked.recv_timeout(HANG).unwrap().0, 200);
        unlinker.join().unwrap();
        linker.join().unwrap();
        assert_eq!(
            *rig.fakes[0].session.lock().unwrap(),
            ["unlink ended", "link"]
        );
        assert_eq!(row(&rig, "chat")["state"], "linked");
    }

    #[test]
    fn a_second_link_or_unlink_supersedes_a_pending_link() {
        let rig = rig(&[("chat", true, Some("me"))], no_script);
        let (_gate1_tx, gate1_rx) = tokio::sync::oneshot::channel();
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec!["scan".into()],
            qrs: vec!["qr-1".into()],
            codes: vec![],
            gate: Some(gate1_rx),
            outcome: Ok(()),
        });
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec![],
            qrs: vec![],
            codes: vec![],
            gate: None,
            outcome: Ok(()),
        });
        let (worker, first_rx) = spawn_link(&rig, "chat");
        wait_qr(&rig, "chat", "qr-1");
        let (status, second) = post(&rig, "link", json!({ "channel": "chat" }));
        assert_eq!((status, &second["channel"]), (200, &json!("chat")));
        let (first_status, first_body) = first_rx.recv_timeout(HANG).unwrap();
        worker.join().unwrap();
        assert_eq!(
            (first_status, first_body),
            (
                409,
                json!({
                    "error": "superseded",
                    "reason": "Another link of Fake took over.",
                })
            )
        );
        assert_eq!(row(&rig, "chat")["state"], "linked");
        assert!(row(&rig, "chat")["qr"].is_null());

        let (_gate2_tx, gate2_rx) = tokio::sync::oneshot::channel();
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec!["scan".into()],
            qrs: vec!["qr-2".into()],
            codes: vec![],
            gate: Some(gate2_rx),
            outcome: Ok(()),
        });
        let (worker, pending_rx) = spawn_link(&rig, "chat");
        wait_qr(&rig, "chat", "qr-2");
        assert_eq!(
            post(&rig, "unlink", json!({ "channel": "chat" })),
            (200, json!({ "channel": "chat" }))
        );
        let (pending_status, pending_body) = pending_rx.recv_timeout(HANG).unwrap();
        worker.join().unwrap();
        assert_eq!(
            (pending_status, pending_body),
            (
                409,
                json!({
                    "error": "superseded",
                    "reason": "Another link of Fake took over.",
                })
            )
        );
        assert_eq!(row(&rig, "chat")["state"], "unlinked");
        assert!(row(&rig, "chat")["qr"].is_null());
    }

    #[test]
    fn a_standing_step_and_refusal_word_follow_link_run_and_send() {
        let mut refusals = HashMap::new();
        refusals.insert(
            "chat".to_string(),
            BTreeMap::from([
                (
                    "no_chat".to_string(),
                    "This device has no iMessage chat with yourself yet.".to_string(),
                ),
                (
                    "strategy".to_string(),
                    "macOS is not letting Taji control Messages.".to_string(),
                ),
            ]),
        );
        let rig = rig_with_refusals(&[("chat", true, Some("me"))], refusals, no_script);
        assert_eq!(rig.channels.standing("nope"), None);
        assert_eq!(rig.channels.standing("chat"), Some((None, None)));

        let mut feed = rig.changes.subscribe();
        let mut framed = || {
            let mut any = false;
            while let Ok(Stamped(_, event)) = feed.try_recv() {
                any |= matches!(event, ModelEvent::Changed { path } if path == "channels");
            }
            any
        };

        // A pending link keeps its last `at` step, then a `Word` failure keeps `(word, step)` and answers 502 with the manifest's sentence.
        let (fail_tx, fail_rx) = tokio::sync::oneshot::channel();
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec!["access".into(), "chat".into()],
            qrs: vec![],
            codes: vec![],
            gate: Some(fail_rx),
            outcome: Err(Failed::Word("no_chat".into())),
        });
        let (worker, done_rx) = spawn_link(&rig, "chat");
        until("saw standing chat", || {
            rig.channels.standing("chat") == Some((Some("chat".into()), None))
        });
        assert!(framed(), "channels framed when standing moved");
        fail_tx.send(()).unwrap();
        let (status, body) = done_rx.recv_timeout(HANG).unwrap();
        worker.join().unwrap();
        assert_eq!(status, 502);
        assert_eq!(
            body["reason"],
            "This device has no iMessage chat with yourself yet."
        );
        assert!(row(&rig, "chat")["error"].is_null());
        assert_eq!(
            rig.channels.standing("chat"),
            Some((None, Some(("no_chat".into(), Some("chat".into())))))
        );
        assert!(framed(), "channels framed on word failure");

        // A word with no manifest sentence reads as the word itself.
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec![],
            qrs: vec![],
            codes: vec![],
            gate: None,
            outcome: Err(Failed::Word("unmapped_word".into())),
        });
        let (status, body) = post(&rig, "link", json!({ "channel": "chat" }));
        assert_eq!(status, 502);
        assert_eq!(body["reason"], "unmapped_word");
        assert_eq!(
            rig.channels.standing("chat"),
            Some((None, Some(("unmapped_word".into(), None))))
        );
        let _ = framed();

        // While a later link is pending, `standing` reports its in-flight step beside the kept failure; once it lands, the failure clears.
        let (ok_tx, ok_rx) = tokio::sync::oneshot::channel();
        rig.fakes[0].link_gates.lock().unwrap().push_back(LinkGate {
            at: vec!["access".into()],
            qrs: vec![],
            codes: vec![],
            gate: Some(ok_rx),
            outcome: Ok(()),
        });
        let (worker, done_rx) = spawn_link(&rig, "chat");
        until("saw pending access", || {
            rig.channels.standing("chat")
                == Some((Some("access".into()), Some(("unmapped_word".into(), None))))
        });
        ok_tx.send(()).unwrap();
        let (status, _) = done_rx.recv_timeout(HANG).unwrap();
        worker.join().unwrap();
        assert_eq!(status, 200);
        assert_eq!(rig.channels.standing("chat"), Some((None, None)));

        // A `run` that ends in a `Failed::Word` sets `error` and `failed`, and is not run again until the next link.
        // The last link's `run` must be past its outcome check first, or it takes the word queued for the next one.
        until("the last link's run went live", || {
            rig.fakes[0].live.load(Ordering::SeqCst) == 1
        });
        rig.fakes[0].runs.store(0, Ordering::SeqCst);
        rig.fakes[0]
            .run_outcomes
            .lock()
            .unwrap()
            .push_back(Failed::Word("strategy".into()));
        let (status, _) = post(&rig, "link", json!({ "channel": "chat" }));
        assert_eq!(status, 200);
        until("saw run error", || {
            row(&rig, "chat")["error"] == "macOS is not letting Taji control Messages."
        });
        assert_eq!(
            rig.channels.standing("chat"),
            Some((None, Some(("strategy".into(), None))))
        );
        assert_eq!(
            rig.fakes[0].runs.load(Ordering::SeqCst),
            1,
            "a run ended by a word does not rerun"
        );

        // A landed send clears the run's word and row error.
        let (status, _) = post(&rig, "send", json!({ "text": "hi" }));
        assert_eq!(status, 200);
        assert!(row(&rig, "chat")["error"].is_null());
        assert_eq!(rig.channels.standing("chat"), Some((None, None)));

        // A send failing with a word sets the row error and kept failure; unlink clears both.
        rig.fakes[0]
            .send_outcomes
            .lock()
            .unwrap()
            .push_back(Err(Failed::Word("strategy".into())));
        let (status, body) = post(&rig, "send", json!({ "text": "hi" }));
        assert_eq!(status, 502);
        assert_eq!(
            body["reason"],
            "macOS is not letting Taji control Messages."
        );
        assert_eq!(
            row(&rig, "chat")["error"],
            "macOS is not letting Taji control Messages."
        );
        assert_eq!(
            rig.channels.standing("chat"),
            Some((None, Some(("strategy".into(), None))))
        );
        assert_eq!(post(&rig, "unlink", json!({ "channel": "chat" })).0, 200);
        assert!(row(&rig, "chat")["error"].is_null());
        assert_eq!(rig.channels.standing("chat"), Some((None, None)));
    }
}
