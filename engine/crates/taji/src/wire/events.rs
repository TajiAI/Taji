//! `GET /read/events[?after=<seq>]`: the run's last 500 trading, link, agent and plugin events,
//! and `GET /read/agent/clients/<desk>`, the outside MCP clients' acts among them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use percent_encoding::percent_decode_str;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use taji_brokerage::{Instrument, OrderSource};
use taji_plugin::Scope;
use taji_trading::{Actor, ModelEvent};
use tokio::sync::broadcast::error::RecvError;

use super::remote::Opened;
use super::ws::{Stamped, Stamper};
use super::{Reply, Request, bad_ask, in_process};
use crate::agent::{ADAPTERS, ChatRef};

const KEPT: usize = 500;

pub type App = Arc<dyn Fn(Request) -> Reply + Send + Sync>;

/// The run's last 500 trading, link, agent and plugin events, oldest first.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct EventLog {
    /// This run's newest `seq`, counting from the boot's Unix microsecond.
    pub seq: u64,
    /// The events with `seq` past `after` when `after` is given.
    pub rows: Vec<Event>,
}

/// One thing that happened: an order's outcome, an approval parked, a venue's relink due, an
/// agent's desk write, a phone signed in, or a plugin's row. A member a kind does not carry is `null`.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Event {
    /// Counts up from the boot's Unix microsecond.
    pub seq: u64,
    /// The Unix second it happened, the outcome's own when it carries one.
    pub at_utc: i64,
    #[serde(flatten)]
    pub deed: Deed,
    /// The account it concerns, off `link.accounts` (a `plugin` row's as the plugin names it).
    pub account: Option<EventAccount>,
    /// The approval's id on a `parked` event.
    pub approval: Option<String>,
    /// The venue on a `relink` event.
    pub venue: Option<String>,
    /// The chat whose bridge sent the act, on an `acted` event with a known `x-taji-chat` tag.
    pub agent: Option<ChatRef>,
    /// The ACP `toolCallId` of the tool call that made the act, on an `acted` event with `agent`:
    /// the one open call of that chat whose input is the act's route and body, else `null`.
    pub call: Option<String>,
    /// The node the act answered, on an `acted` event; the plugin's node, on a `plugin` event.
    pub node: Option<String>,
    /// Where to undo the act, on an `acted` event whose answer's `seq` is a `desk/<id>/undo` frame's.
    pub undo: Option<Undo>,
    /// The desk an `acted` event wrote: the target's `desk/<id>`, else `desks/new`'s answered `desk`.
    pub desk: Option<String>,
    /// The outside MCP client whose bridge sent the act, on an `acted` event with no `x-taji-chat`.
    pub client: Option<ClientRef>,
    /// The Remote Control session a `signed_in` event opened, as `GET /read/remote` lists it.
    pub session: Option<String>,
}

/// What an order's outcome said, as `trading/<acct>/outcomes` rows carry it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Deed {
    pub kind: EventKind,
    /// The event in words.
    pub title: Option<String>,
    /// A refusal's or rejection's reason, a halt's reason, a `plugin` row's detail.
    pub words: Option<String>,
    /// The order's id.
    pub order: Option<String>,
    pub side: Option<OrderSide>,
    /// A decimal string.
    pub qty: Option<String>,
    /// The order's resting price, or its fill's average; a decimal string.
    pub price: Option<String>,
    /// A stop limit's stop; a decimal string.
    pub stop: Option<String>,
    /// What a `modified` order rested at before.
    pub was: Option<Was>,
    pub instrument: Option<Instrument>,
    pub source: Option<Source>,
    /// The source as a person reads it: `you`, `flatten`, `reconciler`, `Taji`, `agent` or a seat's name.
    pub who: Option<String>,
}

/// An event's kind: an order's outcome, or what a link, an approval, the agent, a phone or a plugin did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Filled,
    ExitFired,
    Partial,
    Cancelled,
    Rejected,
    Refused,
    Placed,
    Modified,
    TradingHalted,
    Parked,
    Relink,
    Acted,
    SignedIn,
    Plugin,
}

/// An order's side, lowercase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum OrderSide {
    Buy,
    Sell,
}

/// What a modified order rested at before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Was {
    /// Its resting price; a decimal string.
    pub price: Option<String>,
    /// Its stop; a decimal string.
    pub stop: Option<String>,
}

/// Who sent an order: an order's source, or the actor who moved a plan's leg.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Source {
    Order(OrderSource),
    Actor(Actor),
}

/// An account as an event names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventAccount {
    /// The account's handle.
    pub id: String,
    /// What the user reads the account as.
    pub alias: String,
    /// `null` where a plugin's row names none.
    pub brokerage: Option<String>,
    /// `null` where a plugin's row names none, and on the sim book.
    pub tail: Option<String>,
    /// Whether it is a live account, not a paper one.
    pub live: bool,
}

/// One row a compiled-in plugin adds to the events log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginEvent {
    /// The plugin's node the row concerns, as `changed <node>` names it.
    pub node: String,
    pub title: String,
    pub words: Option<String>,
    /// The account it concerns, as the plugin names it.
    pub account: Option<EventAccount>,
}

/// A desk write's place in the Desk's undo stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Undo {
    /// The desk written.
    pub desk: String,
    /// The `/ws/live` frame of `desk/<desk>/undo`.
    pub seq: u64,
}

/// What an outside MCP client calls itself, told as `x-taji-client`: a label, never a grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ClientRef {
    /// One per bridge connection.
    pub session: String,
    /// The client's own name (`clientInfo.name`).
    pub name: String,
    /// The client's version, when it told one.
    pub version: Option<String>,
    /// The client's title for this session, when it told one.
    pub title: Option<String>,
    /// The first agent id of the Agent panel's adapters that the lowercased `name` holds.
    pub mark: Option<String>,
}

impl ClientRef {
    /// `x-taji-client`'s percent-encoded JSON `{session, name, version?, title?}`;
    /// `None` when undecodable, over 1024 bytes decoded, or `session` or `name` empty.
    pub fn told(header: &str) -> Option<Self> {
        #[derive(Deserialize)]
        struct Told {
            session: String,
            name: String,
            version: Option<String>,
            title: Option<String>,
        }
        let bytes: Vec<u8> = percent_decode_str(header).collect();
        if bytes.len() > 1024 {
            return None;
        }
        let told: Told = serde_json::from_slice(&bytes).ok()?;
        if told.session.is_empty() || told.name.is_empty() {
            return None;
        }
        let lower = told.name.to_lowercase();
        let mark = (ADAPTERS.iter())
            .find(|adapter| lower.contains(adapter.id))
            .map(|adapter| adapter.id.to_string());
        Some(Self {
            session: told.session,
            name: told.name,
            version: told.version,
            title: told.title,
            mark,
        })
    }
}

/// The outside MCP client sessions that acted on a desk, newest `last_at_utc` first.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ClientSessions(pub Vec<ClientSession>);

/// One outside MCP client session on a desk: the client as its newest act told it, its acts newest first.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ClientSession {
    /// One per bridge connection.
    pub session: String,
    /// The client's own name.
    pub name: String,
    /// The client's version, when it told one.
    pub version: Option<String>,
    /// The client's title for this session, when it told one.
    pub title: Option<String>,
    /// The Agent panel adapter's id its name holds, for the mark beside it.
    pub mark: Option<String>,
    /// Its first act on the desk, a Unix second.
    pub first_at_utc: i64,
    /// Its newest act on the desk, a Unix second.
    pub last_at_utc: i64,
    pub acts: Vec<ClientAct>,
}

/// One `acted` event of a client session.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ClientAct {
    /// The event's `seq`.
    pub seq: u64,
    /// The Unix second it acted.
    pub at_utc: i64,
    /// The act in words, as the event's.
    pub title: String,
    /// The node it changed, when it names one.
    pub node: Option<String>,
    /// The event's `undo` while its frame is still the desk's newest `desk/<desk>/undo`.
    pub undo: Option<Undo>,
}

/// The log exists from the kernel's boot, whether or not the wire listens: a
/// compiled-in plugin appends from then on, and the log reads the kernel only
/// once [`Self::start`] hands it the wire's answer.
pub struct Events {
    app: OnceLock<App>,
    changes: Stamper,
    now: Arc<dyn Fn() -> i64 + Send + Sync>,
    state: Mutex<State>,
}

struct State {
    seq: u64,
    rows: VecDeque<Event>,
    outcomes: HashMap<String, i64>,
    approvals: HashSet<String>,
    relink: HashSet<String>,
}

impl Events {
    #[must_use]
    pub fn new(changes: Stamper) -> Arc<Self> {
        Self::with_clock(changes, Arc::new(super::now))
    }

    #[must_use]
    pub fn with_clock(changes: Stamper, now: Arc<dyn Fn() -> i64 + Send + Sync>) -> Arc<Self> {
        let seq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_micros() as u64);
        Arc::new(Self {
            app: OnceLock::new(),
            changes,
            now,
            state: Mutex::new(State {
                seq,
                rows: VecDeque::with_capacity(KEPT),
                outcomes: HashMap::new(),
                approvals: HashSet::new(),
                relink: HashSet::new(),
            }),
        })
    }

    /// Reads `app` from now on: the kernel's outcomes, approvals and link.
    ///
    /// # Panics
    /// On a second start.
    pub fn start(self: &Arc<Self>, app: App, runtime: &tokio::runtime::Handle) {
        self.reads(app);
        let mut feed = self.changes.subscribe();
        let me = self.clone();
        runtime.spawn(async move {
            // A `relink` standing at boot is said once.
            let boot = me.clone();
            let _ = tokio::task::spawn_blocking(move || boot.on_link()).await;
            let mut hourly = tokio::time::interval(Duration::from_secs(3600));
            hourly.tick().await;
            loop {
                tokio::select! {
                    _ = hourly.tick() => {
                        let me = me.clone();
                        let _ = tokio::task::spawn_blocking(move || me.on_link()).await;
                    }
                    item = feed.recv() => match item {
                        Ok(Stamped(_, event)) => {
                            let me = me.clone();
                            let _ = tokio::task::spawn_blocking(move || me.handle(&event)).await;
                        }
                        Err(RecvError::Lagged(_)) => {
                            let me = me.clone();
                            let _ = tokio::task::spawn_blocking(move || me.lagged()).await;
                        }
                        Err(RecvError::Closed) => return,
                    }
                }
            }
        });
    }

    #[must_use]
    pub fn route(&self, request: &Request) -> Option<Reply> {
        if request.method != "GET" {
            return None;
        }
        if let Some(desk) = request.path.strip_prefix("/read/agent/clients/") {
            return Some(Reply::of(200, &self.clients(desk)));
        }
        let rest = request.path.strip_prefix("/read/events")?;
        if !rest.is_empty() && !rest.starts_with('?') {
            return None;
        }
        let after = match rest.strip_prefix('?').unwrap_or_default() {
            "" => None,
            query => match query.strip_prefix("after=") {
                Some(val) if !val.contains('&') => match val.parse::<u64>() {
                    Ok(seq) => Some(seq),
                    Err(_) => return Some(bad_ask("after must be a sequence number")),
                },
                _ => return Some(bad_ask("events takes only ?after=<seq>")),
            },
        };
        Some(self.read(after))
    }

    #[must_use]
    pub fn read(&self, after: Option<u64>) -> Reply {
        let state = self.state.lock().expect("never poisoned");
        let rows = (state.rows.iter())
            .filter(|row| after.is_none_or(|seq| row.seq > seq))
            .cloned()
            .collect();
        Reply::of(
            200,
            &EventLog {
                seq: state.seq,
                rows,
            },
        )
    }

    fn clients(&self, desk: &str) -> ClientSessions {
        let state = self.state.lock().expect("never poisoned");
        let mut sessions: Vec<ClientSession> = Vec::new();
        for ev in state.rows.iter().rev() {
            let Some(client) = ev
                .client
                .as_ref()
                .filter(|_| ev.desk.as_deref() == Some(desk))
            else {
                continue;
            };
            let act = ClientAct {
                seq: ev.seq,
                at_utc: ev.at_utc,
                title: ev.deed.title.clone().unwrap_or_default(),
                node: ev.node.clone(),
                undo: (ev.undo.clone()).filter(|undo| self.changes.newest(undo.seq)),
            };
            match sessions
                .iter_mut()
                .find(|one| one.session == client.session)
            {
                Some(one) => {
                    one.first_at_utc = ev.at_utc;
                    one.acts.push(act);
                }
                None => sessions.push(ClientSession {
                    session: client.session.clone(),
                    name: client.name.clone(),
                    version: client.version.clone(),
                    title: client.title.clone(),
                    mark: client.mark.clone(),
                    first_at_utc: ev.at_utc,
                    last_at_utc: ev.at_utc,
                    acts: vec![act],
                }),
            }
        }
        ClientSessions(sessions)
    }

    pub fn handle(&self, event: &ModelEvent) {
        match event {
            ModelEvent::Changed { path } if path == "events" => {}
            ModelEvent::Changed { path } if path == "approvals" => self.on_approvals(),
            ModelEvent::Changed { path } if path == "link" => self.on_link(),
            ModelEvent::Link { .. } => self.on_link(),
            ModelEvent::Changed { path } => {
                if let Some(acct) = outcome_account(path) {
                    self.on_outcomes(acct, None);
                }
            }
            ModelEvent::Failed { .. } => {}
        }
    }

    pub fn lagged(&self) {
        if let Some(link) = self.get("/read/link") {
            self.check_relink(&link);
            if let Some(accounts) = link["accounts"].as_array() {
                for entry in accounts {
                    if entry["bound"] == Value::Bool(false) {
                        continue;
                    }
                    if let Some(acct) = entry["id"].as_str() {
                        self.on_outcomes(acct, Some(&link));
                    }
                }
            }
        }
        self.on_approvals();
    }

    fn on_outcomes(&self, acct: &str, link: Option<&Value>) {
        let Some(outcomes) = self.get(&format!("/read/trading/{acct}/outcomes")) else {
            return;
        };
        let Some(list) = outcomes.as_array() else {
            return;
        };
        let mut account = None;
        let mut batch = Vec::new();
        let mut state = self.state.lock().expect("never poisoned");
        let mut last = state.outcomes.get(acct).copied();
        for item in list {
            let Some(n) = item["n"].as_i64() else {
                continue;
            };
            if last.is_some_and(|prev| n <= prev) {
                continue;
            }
            last = Some(n);
            let deed = match serde_json::from_value::<Deed>(item.clone()) {
                Ok(deed) => deed,
                Err(err) => {
                    log::warn!("events: {acct}'s outcome {n} is not a deed: {err}");
                    continue;
                }
            };
            let resolved = account
                .get_or_insert_with(|| self.resolve_account(acct, link))
                .clone();
            let mut ev = row(
                item["at_utc"].as_i64().unwrap_or_else(&*self.now),
                deed.kind,
            );
            ev.deed = deed;
            ev.account = resolved;
            batch.push(ev);
        }
        if let Some(n) = last {
            state.outcomes.insert(acct.to_string(), n);
        }
        self.append(state, batch);
    }

    fn on_approvals(&self) {
        let Some(approvals) = self.get("/read/approvals") else {
            return;
        };
        let Some(list) = approvals.as_array() else {
            return;
        };
        let now = (self.now)();
        let mut link = None;
        let mut batch = Vec::new();
        let mut state = self.state.lock().expect("never poisoned");
        for item in list {
            if item["state"] != "pending" {
                continue;
            }
            let Some(id) = item["id"].as_str() else {
                continue;
            };
            if !state.approvals.insert(id.to_string()) {
                continue;
            }
            let account = match item["account"].as_str() {
                Some(acct) => {
                    let link = link.get_or_insert_with(|| self.get("/read/link"));
                    account_from_link(link.as_ref(), acct)
                }
                None => None,
            };
            let mut ev = row(now, EventKind::Parked);
            ev.approval = Some(id.to_string());
            ev.deed.title = item["summary"].as_str().map(str::to_string);
            ev.account = account;
            batch.push(ev);
        }
        self.append(state, batch);
    }

    /// A Remote Control session a pairing or a phone's passkey sign-in opened: a `signed_in` row naming the phone.
    pub fn signed_in(&self, opened: &Opened) {
        let mut ev = row((self.now)(), EventKind::SignedIn);
        let did = if opened.paired {
            "paired with"
        } else {
            "signed in to"
        };
        ev.deed.title = Some(format!("{} {did} Remote Control", opened.device));
        ev.deed.words = opened.ip.as_ref().map(|ip| format!("From {ip}"));
        ev.session = Some(opened.session.clone());
        let state = self.state.lock().expect("never poisoned");
        self.append(state, vec![ev]);
    }

    /// A row a compiled-in plugin adds ([`crate::native::Native::event`]): a `plugin` row.
    pub fn plugin(&self, event: PluginEvent) {
        let mut ev = row((self.now)(), EventKind::Plugin);
        ev.node = Some(event.node);
        ev.deed.title = Some(event.title);
        ev.deed.words = event.words;
        ev.account = event.account;
        let state = self.state.lock().expect("never poisoned");
        self.append(state, vec![ev]);
    }

    fn on_link(&self) {
        if let Some(link) = self.get("/read/link") {
            self.check_relink(&link);
        }
    }

    fn check_relink(&self, link: &Value) {
        let Some(venues) = link["venues"].as_object() else {
            return;
        };
        let now = (self.now)();
        let mut batch = Vec::new();
        let mut state = self.state.lock().expect("never poisoned");
        state
            .relink
            .retain(|venue| venues.get(venue).is_some_and(|v| v["relink"] == true));
        for (venue, entry) in venues {
            if entry["relink"] != true || !state.relink.insert(venue.clone()) {
                continue;
            }
            let at = match entry["expired"] == true {
                true => now,
                false => entry["refresh_by_utc"].as_i64().unwrap_or(now),
            };
            let mut ev = row(at, EventKind::Relink);
            ev.venue = Some(venue.clone());
            ev.deed.title = Some(format!("{} sign-in expires", venue_name(venue)));
            batch.push(ev);
        }
        self.append(state, batch);
    }

    /// An agent's desk write that answered 2xx ([`acts`]): an `acted` row titled
    /// by [`act_title`], `agent` the chat [`crate::agent::Agent::tagged`] named,
    /// `call` its tool call [`crate::agent::Agent::call_of`] named, `client` the outside client, `node` the answer's, `undo` `{desk, seq}` when
    /// the answer's `seq` is a `desk/<desk>/undo` frame's: an act that moved no
    /// undo answer offers none. A client's act on a desk frames `agent/clients/<desk>`.
    pub fn acted(
        &self,
        target: &str,
        answer: &Value,
        agent: Option<ChatRef>,
        call: Option<String>,
        client: Option<ClientRef>,
    ) {
        let mut ev = row((self.now)(), EventKind::Acted);
        ev.deed.title = Some(act_title(target));
        ev.deed.who = Some("agent".into());
        ev.agent = agent;
        ev.call = call;
        ev.node = answer["node"].as_str().map(str::to_string);
        // A desk's id as its frames spell it, whichever spelling the target used.
        let written = (target.strip_prefix("desk/"))
            .and_then(|rest| rest.split('/').next())
            .map(|id| uuid::Uuid::parse_str(id).map_or(id.to_string(), |id| id.to_string()));
        if let (Some(desk), Some(seq)) = (&written, answer["seq"].as_u64())
            && self.changes.path(seq) == Some(format!("desk/{desk}/undo"))
        {
            ev.undo = Some(Undo {
                desk: desk.to_string(),
                seq,
            });
        }
        ev.desk = match written {
            Some(desk) => Some(desk),
            None if target == "desks/new" => answer["desk"].as_str().map(str::to_string),
            None => None,
        };
        let framed = (ev.desk.clone()).filter(|_| client.is_some());
        ev.client = client;
        let state = self.state.lock().expect("never poisoned");
        self.append(state, vec![ev]);
        if let Some(desk) = framed {
            let _ = self.changes.send(ModelEvent::Changed {
                path: format!("agent/clients/{desk}"),
            });
        }
    }

    fn append(&self, mut state: std::sync::MutexGuard<'_, State>, batch: Vec<Event>) {
        if batch.is_empty() {
            return;
        }
        for mut ev in batch {
            state.seq += 1;
            ev.seq = state.seq;
            if state.rows.len() == KEPT {
                state.rows.pop_front();
            }
            state.rows.push_back(ev);
        }
        drop(state);
        let _ = self.changes.send(ModelEvent::Changed {
            path: "events".into(),
        });
    }

    fn resolve_account(&self, acct: &str, link: Option<&Value>) -> Option<EventAccount> {
        match link {
            Some(link) => account_from_link(Some(link), acct),
            None => account_from_link(self.get("/read/link").as_ref(), acct),
        }
    }

    fn reads(&self, app: App) {
        assert!(self.app.set(app).is_ok(), "a second start");
    }

    fn get(&self, path: &str) -> Option<Value> {
        let reply = (self.app.get()?)(in_process(
            "GET",
            path.to_string(),
            Vec::new(),
            Scope::Local,
        ))
        .settled();
        (reply.status == 200)
            .then(|| serde_json::from_slice(&reply.body).ok())
            .flatten()
    }
}

fn row(at_utc: i64, kind: EventKind) -> Event {
    Event {
        seq: 0,
        at_utc,
        deed: Deed {
            kind,
            title: None,
            words: None,
            order: None,
            side: None,
            qty: None,
            price: None,
            stop: None,
            was: None,
            instrument: None,
            source: None,
            who: None,
        },
        account: None,
        approval: None,
        venue: None,
        agent: None,
        call: None,
        node: None,
        undo: None,
        desk: None,
        client: None,
        session: None,
    }
}

/// Whether a verb `target` is a desk write an agent's 2xx makes an `acted` row
/// of: its first segment `desk` or `desks`.
pub(super) fn acts(target: &str) -> bool {
    matches!(target.split('/').next(), Some("desk" | "desks"))
}

/// An act's title in words: a chart tool's name with spaces, an add's object,
/// else the route's last two literal segments.
fn act_title(target: &str) -> String {
    let parts: Vec<&str> = target.split('/').collect();
    let rest: &[&str] = match parts.as_slice() {
        ["desk", _desk, rest @ ..] => rest,
        all => all,
    };
    let words = |s: &str| s.replace('_', " ");
    match rest {
        ["chart", .., tool] => words(tool),
        ["watches", "add"] => "add alert".into(),
        ["watchlist", "add"] => "add to watchlist".into(),
        ["series", "add"] => "add comparison".into(),
        ["notes", "add"] => "add note".into(),
        [.., noun, verb] => format!("{} {}", words(noun), words(verb)),
        [verb] => format!("desk {}", words(verb)),
        [] => "desk".into(),
    }
}

fn account_from_link(link: Option<&Value>, acct: &str) -> Option<EventAccount> {
    let accounts = link?["accounts"].as_array()?;
    let found = accounts
        .iter()
        .find(|row| row["id"].as_str() == Some(acct))?;
    serde_json::from_value(found.clone()).ok()
}

fn outcome_account(path: &str) -> Option<&str> {
    let acct = path.strip_prefix("trading/")?.strip_suffix("/outcomes")?;
    (!acct.is_empty() && !acct.contains('/')).then_some(acct)
}

pub(super) fn venue_name(venue: &str) -> String {
    if let Some(known) = taji_types::Venue::from_wire(venue) {
        let name = taji_trading::venues::facts(known).name;
        if !name.is_empty() {
            return name.to_string();
        }
    }
    let mut chars = venue.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    use serde_json::json;

    use super::*;

    struct Rig {
        nodes: Arc<Mutex<HashMap<String, Value>>>,
        outcomes_reads: Arc<AtomicUsize>,
        clock: Arc<AtomicI64>,
        changes: Stamper,
        events: Arc<Events>,
    }

    impl Rig {
        fn new(boot_utc: i64) -> Self {
            Self::with_nodes(boot_utc, [])
        }

        fn with_nodes(
            boot_utc: i64,
            initial: impl IntoIterator<Item = (&'static str, Value)>,
        ) -> Self {
            let mut map = HashMap::new();
            map.insert(
                "/read/link".into(),
                json!({
                    "venues": {},
                    "accounts": [
                        {
                            "id": "alpaca_live_0000",
                            "alias": "Main",
                            "brokerage": "Alpaca",
                            "tail": "0000",
                            "live": true,
                            "bound": true,
                        },
                        {
                            "id": "taji_sim",
                            "alias": "Sim",
                            "brokerage": "Sim",
                            "tail": null,
                            "live": false,
                            "bound": true,
                        },
                    ],
                }),
            );
            map.insert("/read/approvals".into(), json!([]));
            for (k, v) in initial {
                map.insert(k.into(), v);
            }
            let nodes = Arc::new(Mutex::new(map));
            let outcomes_reads = Arc::new(AtomicUsize::new(0));
            let clock = Arc::new(AtomicI64::new(boot_utc));
            let changes = Stamper::booted();
            let app_nodes = nodes.clone();
            let app_reads = outcomes_reads.clone();
            let app: App = Arc::new(move |req| {
                if req.path.ends_with("/outcomes") {
                    app_reads.fetch_add(1, Ordering::SeqCst);
                }
                match app_nodes.lock().expect("lock").get(&req.path) {
                    Some(body) => Reply::json(200, body),
                    None => Reply::refusal(crate::wire::Code::NoNode, "not found"),
                }
            });
            let now_clock = clock.clone();
            let events = Events::with_clock(
                changes.clone(),
                Arc::new(move || now_clock.load(Ordering::SeqCst)),
            );
            events.reads(app);
            events.on_link();
            Self {
                nodes,
                outcomes_reads,
                clock,
                changes,
                events,
            }
        }

        fn set(&self, path: &str, body: Value) {
            self.nodes
                .lock()
                .expect("lock")
                .insert(path.to_string(), body);
        }

        fn changed(&self, path: &str) {
            self.events.handle(&ModelEvent::Changed {
                path: path.to_string(),
            });
        }

        fn read(&self, query: &str) -> (u16, Value) {
            let path = if query.is_empty() {
                "/read/events".to_string()
            } else {
                format!("/read/events?{query}")
            };
            let reply = self
                .events
                .route(&in_process("GET", path, Vec::new(), Scope::Local))
                .expect("routed");
            if reply.status == 200 {
                let text = String::from_utf8_lossy(&reply.body);
                crate::wire::answers::conforms(
                    "GET",
                    "/read/events",
                    "",
                    200,
                    "application/json",
                    &text,
                )
                .unwrap_or_else(|fault| panic!("{fault}"));
            }
            let body: Value = serde_json::from_slice(&reply.body).unwrap_or_default();
            (reply.status, body)
        }

        fn rows(&self) -> Vec<Value> {
            let (status, body) = self.read("");
            assert_eq!(status, 200);
            body["rows"].as_array().expect("rows array").clone()
        }
    }

    fn outcome(n: i64, kind: &str, order: &str, title: &str) -> Value {
        json!({
            "n": n,
            "at_utc": 1_700_000_000 + n,
            "kind": kind,
            "order": order,
            "title": title,
            "side": "buy",
            "qty": "10",
            "price": "191.40",
            "stop": null,
            "was": null,
            "instrument": { "Equity": { "symbol": "AAPL" } },
            "source": { "Agent": "claude" },
            "who": "agent",
            "words": null,
        })
    }

    /// A repriced plan leg's source is the `Actor` that moved it, not an order's source.
    #[test]
    fn a_moved_legs_source_is_the_actor_that_moved_it() {
        let rig = Rig::new(1_700_000_000);
        let actor = json!({ "Agent": { "session_id": "s1", "rationale": "tighten" } });
        let mut leg = outcome(1, "modified", "", "SL modified on AAPL");
        leg["source"] = actor.clone();
        rig.set("/read/trading/taji_sim/outcomes", json!([leg]));
        rig.changed("trading/taji_sim/outcomes");
        assert_eq!(rig.rows()[0]["source"], actor);
    }

    #[test]
    fn outcomes_is_reread_on_every_changed_outcomes_and_copies_each_kind() {
        let rig = Rig::new(1_700_000_000);
        let mut rx = rig.changes.subscribe();
        rig.set(
            "/read/trading/alpaca_live_0000/outcomes",
            json!([
                outcome(1, "filled", "ord-1", "Bought 10 AAPL @ 191.40"),
                outcome(2, "partial", "ord-2", "Limit order partially executed on AAPL"),
                outcome(3, "cancelled", "ord-3", "Cancelled Buy 10 AAPL"),
                outcome(4, "rejected", "ord-4", "Rejected Buy 10 AAPL"),
                outcome(5, "exit_fired", "ord-5", "TP1 executed on AAPL"),
                {
                    "n": 6,
                    "at_utc": 1_700_000_006,
                    "kind": "modified",
                    "order": "ord-6",
                    "title": "SL modified on AAPL",
                    "side": "sell",
                    "qty": "10",
                    "price": null,
                    "stop": "190.00",
                    "was": { "price": null, "stop": "188.50" },
                    "instrument": { "Equity": { "symbol": "AAPL" } },
                    "source": "Human",
                    "who": "you",
                    "words": null,
                },
                {
                    "n": 7,
                    "at_utc": 1_700_000_007,
                    "kind": "trading_halted",
                    "order": null,
                    "title": "Trading halted on Main",
                    "side": null,
                    "qty": null,
                    "price": null,
                    "stop": null,
                    "was": null,
                    "instrument": { "Equity": { "symbol": "AAPL" } },
                    "source": null,
                    "who": null,
                    "words": "daily loss limit",
                },
            ]),
        );
        rig.changed("trading/alpaca_live_0000/outcomes");
        assert_eq!(rig.outcomes_reads.load(Ordering::SeqCst), 1);

        let Stamped(_, event) = rx.try_recv().expect("changed events frame");
        assert_eq!(
            event,
            ModelEvent::Changed {
                path: "events".into()
            }
        );

        let rows = rig.rows();
        assert_eq!(rows.len(), 7);
        let kinds: Vec<&str> = rows.iter().filter_map(|r| r["kind"].as_str()).collect();
        assert_eq!(
            kinds,
            [
                "filled",
                "partial",
                "cancelled",
                "rejected",
                "exit_fired",
                "modified",
                "trading_halted"
            ]
        );
        assert_eq!(
            rows[0]["account"],
            json!({
                "id": "alpaca_live_0000",
                "alias": "Main",
                "brokerage": "Alpaca",
                "tail": "0000",
                "live": true,
            })
        );
        assert_eq!(rows[0]["order"], json!("ord-1"));
        assert_eq!(rows[0]["price"], json!("191.40"));
        assert_eq!(rows[5]["stop"], json!("190.00"));
        assert_eq!(rows[5]["was"]["stop"], json!("188.50"));
        assert_eq!(rows[6]["words"], json!("daily loss limit"));
        assert_eq!(rows[0]["approval"], Value::Null);
        assert_eq!(rows[0]["venue"], Value::Null);

        // A second `changed trading/<acct>/outcomes` rereads the node even when no new row is present.
        rig.changed("trading/alpaca_live_0000/outcomes");
        assert_eq!(rig.outcomes_reads.load(Ordering::SeqCst), 2);
        assert_eq!(rig.rows().len(), 7);
        assert!(rx.try_recv().is_err());

        // A third `changed trading/<acct>/outcomes` with row 8 appends only row 8.
        rig.set(
            "/read/trading/alpaca_live_0000/outcomes",
            json!([
                outcome(7, "trading_halted", "ord-7", "Trading halted on Main"),
                outcome(8, "filled", "ord-8", "Sold 10 AAPL @ 192.00"),
            ]),
        );
        rig.changed("trading/alpaca_live_0000/outcomes");
        assert_eq!(rig.outcomes_reads.load(Ordering::SeqCst), 3);
        let rows = rig.rows();
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[7]["order"], json!("ord-8"));
        assert!(rows[7]["seq"].as_u64() > rows[6]["seq"].as_u64());
    }

    #[test]
    fn parked_approvals_emit_once_for_pending_only() {
        let rig = Rig::new(1_700_000_100);
        rig.set(
            "/read/approvals",
            json!([
                {
                    "id": "ap-1",
                    "state": "pending",
                    "account": "alpaca_live_0000",
                    "summary": "AAPL · BUY · LIMIT 190.00 · 10 shares · DAY on alpaca_live_0000",
                },
                {
                    "id": "ap-2",
                    "state": "approved",
                    "account": "alpaca_live_0000",
                    "summary": "already approved",
                },
                {
                    "id": "ap-3",
                    "state": "declined",
                    "account": null,
                    "summary": "declined link",
                },
                {
                    "id": "ap-4",
                    "state": "expired",
                    "account": null,
                    "summary": "expired link",
                },
            ]),
        );
        rig.changed("approvals");
        let rows = rig.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["kind"], json!("parked"));
        assert_eq!(rows[0]["approval"], json!("ap-1"));
        assert_eq!(
            rows[0]["title"],
            json!("AAPL · BUY · LIMIT 190.00 · 10 shares · DAY on alpaca_live_0000")
        );
        assert_eq!(rows[0]["account"]["id"], json!("alpaca_live_0000"));
        assert_eq!(rows[0]["at_utc"], json!(1_700_000_100));

        // Repeat `changed approvals` with `ap-1` still pending and a new `ap-5` without an account.
        rig.clock.store(1_700_000_120, Ordering::SeqCst);
        rig.set(
            "/read/approvals",
            json!([
                {
                    "id": "ap-1",
                    "state": "pending",
                    "account": "alpaca_live_0000",
                    "summary": "AAPL · BUY · LIMIT 190.00 · 10 shares · DAY on alpaca_live_0000",
                },
                {
                    "id": "ap-5",
                    "state": "pending",
                    "account": null,
                    "summary": "link alpaca live",
                },
            ]),
        );
        rig.changed("approvals");
        let rows = rig.rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["approval"], json!("ap-5"));
        assert_eq!(rows[1]["account"], Value::Null);
        assert_eq!(rows[1]["title"], json!("link alpaca live"));
    }

    #[test]
    fn a_plugin_event_is_one_plugin_row_with_its_node() {
        let rig = Rig::new(1_700_000_500);
        rig.clock.store(1_700_000_510, Ordering::SeqCst);
        let account = EventAccount {
            id: "alpaca_live_0000".into(),
            alias: "Main".into(),
            brokerage: None,
            tail: None,
            live: true,
        };
        rig.events.plugin(PluginEvent {
            node: "desk/alpha/things/breakout".into(),
            title: "breakout halted".into(),
            words: Some("daily loss".into()),
            account: Some(account),
        });
        let rows = rig.rows();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(
            (
                &row["kind"],
                &row["node"],
                &row["title"],
                &row["words"],
                &row["at_utc"]
            ),
            (
                &json!("plugin"),
                &json!("desk/alpha/things/breakout"),
                &json!("breakout halted"),
                &json!("daily loss"),
                &json!(1_700_000_510)
            )
        );
        assert_eq!(row["account"]["id"], json!("alpaca_live_0000"));
        assert_eq!(row["account"]["brokerage"], Value::Null);
    }

    #[test]
    fn an_opened_session_is_a_signed_in_row_naming_the_phone() {
        let rig = Rig::new(1_700_000_800);
        let opened = |paired, session: &str| Opened {
            device: "Work phone".into(),
            session: session.into(),
            paired,
            ip: Some("203.0.113.24".into()),
        };
        rig.events.signed_in(&opened(true, "s_1"));
        rig.events.signed_in(&opened(false, "s_2"));
        let rows = rig.rows();
        let row = |i: usize| {
            (
                &rows[i]["kind"],
                &rows[i]["title"],
                &rows[i]["words"],
                &rows[i]["session"],
            )
        };
        assert_eq!(
            row(0),
            (
                &json!("signed_in"),
                &json!("Work phone paired with Remote Control"),
                &json!("From 203.0.113.24"),
                &json!("s_1")
            )
        );
        assert_eq!(row(1).1, &json!("Work phone signed in to Remote Control"));
    }

    #[test]
    fn a_sign_in_refused_as_dead_is_dated_now_not_its_refresh_by() {
        let rig = Rig::with_nodes(
            1_700_001_000,
            [(
                "/read/link",
                json!({
                    "venues": {
                        "schwab": {
                            "relink": true,
                            "expired": true,
                            "refresh_by_utc": 1_700_400_000,
                        }
                    },
                    "accounts": [],
                }),
            )],
        );
        let rows = rig.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["at_utc"], json!(1_700_001_000));
    }

    #[test]
    fn relink_stands_at_boot_and_fires_on_edge() {
        let rig = Rig::with_nodes(
            1_700_001_000,
            [(
                "/read/link",
                json!({
                    "venues": {
                        "schwab": {
                            "relink": true,
                            "refresh_by_utc": 1_700_086_400,
                        }
                    },
                    "accounts": [],
                }),
            )],
        );
        let rows = rig.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["kind"], json!("relink"));
        assert_eq!(rows[0]["venue"], json!("schwab"));
        assert_eq!(rows[0]["title"], json!("Schwab sign-in expires"));
        assert_eq!(rows[0]["at_utc"], json!(1_700_086_400));
        assert_eq!(rows[0]["account"], Value::Null);

        // Still `relink: true` on subsequent `changed link` -> not said again.
        rig.changed("link");
        assert_eq!(rig.rows().len(), 1);

        // Turns `false` -> clears the edge without emitting.
        rig.set(
            "/read/link",
            json!({
                "venues": {
                    "schwab": {
                        "relink": false,
                        "refresh_by_utc": 1_700_600_000,
                    }
                },
                "accounts": [],
            }),
        );
        rig.changed("link");
        assert_eq!(rig.rows().len(), 1);

        // Turns `true` again (with null `refresh_by_utc` falling back to `now`) -> said again.
        rig.clock.store(1_700_002_000, Ordering::SeqCst);
        rig.set(
            "/read/link",
            json!({
                "venues": {
                    "schwab": {
                        "relink": true,
                        "refresh_by_utc": null,
                    }
                },
                "accounts": [],
            }),
        );
        rig.changed("link");
        let rows = rig.rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["kind"], json!("relink"));
        assert_eq!(rows[1]["at_utc"], json!(1_700_002_000));
    }

    #[test]
    fn lagged_rereads_link_bound_outcomes_and_approvals() {
        let rig = Rig::new(1_700_003_000);
        rig.set(
            "/read/trading/alpaca_live_0000/outcomes",
            json!([outcome(1, "filled", "ord-1", "Bought 10 AAPL @ 191.40")]),
        );
        rig.changed("trading/alpaca_live_0000/outcomes");
        assert_eq!(rig.rows().len(), 1);

        // While lagged, outcome 2 lands on `alpaca_live_0000`, outcome 1 on `taji_sim`,
        // an unbound account also has outcomes (which lag skips), `approvals` parks `ap-9`,
        // and `schwab` flips `relink: true`.
        rig.clock.store(1_700_003_050, Ordering::SeqCst);
        rig.set(
            "/read/link",
            json!({
                "venues": {
                    "schwab": { "relink": true, "refresh_by_utc": 1_700_090_000 }
                },
                "accounts": [
                    {
                        "id": "alpaca_live_0000",
                        "alias": "Main",
                        "brokerage": "Alpaca",
                        "tail": "0000",
                        "live": true,
                        "bound": true,
                    },
                    {
                        "id": "taji_sim",
                        "alias": "Sim",
                        "brokerage": "Sim",
                        "tail": null,
                        "live": false,
                        "bound": true,
                    },
                    {
                        "id": "ibkr_paper_0000",
                        "alias": "IB",
                        "brokerage": "IBKR",
                        "tail": "0000",
                        "live": false,
                        "bound": false,
                    },
                ],
            }),
        );
        rig.set(
            "/read/trading/alpaca_live_0000/outcomes",
            json!([
                outcome(1, "filled", "ord-1", "Bought 10 AAPL @ 191.40"),
                outcome(2, "cancelled", "ord-2", "Cancelled Buy 10 AAPL"),
            ]),
        );
        rig.set(
            "/read/trading/taji_sim/outcomes",
            json!([outcome(10, "rejected", "sim-1", "Rejected Buy 1 SPY")]),
        );
        rig.set(
            "/read/trading/ibkr_paper_0000/outcomes",
            json!([outcome(99, "filled", "ib-1", "Bought 1 ES")]),
        );
        rig.set(
            "/read/approvals",
            json!([{
                "id": "ap-9",
                "state": "pending",
                "account": "alpaca_live_0000",
                "summary": "place on alpaca_live_0000",
            }]),
        );

        rig.events.lagged();

        let rows = rig.rows();
        let kinds: Vec<&str> = rows.iter().filter_map(|r| r["kind"].as_str()).collect();
        assert_eq!(
            kinds,
            ["filled", "relink", "cancelled", "rejected", "parked"]
        );
        assert_eq!(rows[2]["order"], json!("ord-2"));
        assert_eq!(rows[3]["order"], json!("sim-1"));
        assert_eq!(rows[3]["account"]["id"], json!("taji_sim"));
    }

    #[test]
    fn route_filters_by_after_and_refuses_bad_queries() {
        let rig = Rig::new(1_700_004_000);
        rig.set(
            "/read/trading/alpaca_live_0000/outcomes",
            json!([
                outcome(1, "filled", "ord-1", "Bought 10 AAPL @ 191.40"),
                outcome(2, "cancelled", "ord-2", "Cancelled Buy 10 AAPL"),
            ]),
        );
        rig.changed("trading/alpaca_live_0000/outcomes");

        let (status, all) = rig.read("");
        assert_eq!(status, 200);
        let first_seq = all["rows"][0]["seq"].as_u64().expect("seq 1");
        let second_seq = all["rows"][1]["seq"].as_u64().expect("seq 2");
        assert_eq!(all["seq"].as_u64(), Some(second_seq));

        let (status, tail) = rig.read(&format!("after={first_seq}"));
        assert_eq!(status, 200);
        assert_eq!(tail["seq"], json!(second_seq));
        let rows = tail["rows"].as_array().expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["order"], json!("ord-2"));

        let (status, none) = rig.read(&format!("after={second_seq}"));
        assert_eq!(status, 200);
        assert_eq!(none["rows"], json!([]));

        for bad in ["after=abc", "after=-1", "limit=10", "after=1&limit=2"] {
            let (status, body) = rig.read(bad);
            assert_eq!(status, 400, "{bad}: {body}");
            assert_eq!(body["error"], json!("bad_ask"), "{bad}: {body}");
        }
    }

    /// `undo` names the act's `seq` only when that is a `desk/<id>/undo`
    /// frame's: a pan's `seq`, its view frame's, offers no Undo.
    #[test]
    fn an_act_is_one_acted_row_titled_in_words_naming_its_chat_node_and_undo() {
        let rig = Rig::new(1_700_000_000);
        let frame = |path: &str| rig.changes.send(ModelEvent::Changed { path: path.into() });
        frame("desk/d1/chart/2/drawings/7");
        let undo = frame("desk/d1/undo");
        let view = frame("desk/d1/chart/2/view");
        let mut rx = rig.changes.subscribe();
        let chat = ChatRef {
            session: "s1".into(),
            agent: "claude".into(),
            name: "Claude Code".into(),
        };
        rig.events.acted(
            "desk/d1/chart/2/draw_line",
            &json!({ "node": "desk/d1/chart/2/drawings/7", "seq": undo }),
            Some(chat.clone()),
            None,
            None,
        );
        rig.events.acted(
            "desk/d1/chart/2/set_visible_range",
            &json!({ "node": "desk/d1/chart/2/view", "seq": view }),
            Some(chat.clone()),
            None,
            None,
        );
        rig.events
            .acted("desk/d1/watches/add", &json!({}), None, None, None);
        let rows = rig.rows();
        assert_eq!(rows.len(), 3);
        let line = &rows[0];
        assert_eq!(
            (&line["kind"], &line["title"], &line["who"], &line["agent"]),
            (
                &json!("acted"),
                &json!("draw line"),
                &json!("agent"),
                &json!(chat)
            )
        );
        assert_eq!(line["node"], "desk/d1/chart/2/drawings/7");
        assert_eq!(line["undo"], json!({ "desk": "d1", "seq": undo }));
        assert_eq!(rows[1]["undo"], Value::Null, "a pan offers no Undo");
        assert_eq!(
            (
                &rows[2]["title"],
                &rows[2]["agent"],
                &rows[2]["node"],
                &rows[2]["undo"]
            ),
            (
                &json!("add alert"),
                &Value::Null,
                &Value::Null,
                &Value::Null
            )
        );
        assert!(matches!(
            rx.try_recv(),
            Ok(Stamped(_, ModelEvent::Changed { path })) if path == "events"
        ));
    }

    #[test]
    fn an_acted_row_carries_the_call_it_was_given() {
        let rig = Rig::new(1_700_000_000);
        rig.events.acted(
            "desk/d1/chart/add_annotation",
            &json!({}),
            None,
            Some("c1".into()),
            None,
        );
        rig.set(
            "/read/link",
            json!({ "accounts": [], "venues": { "alpaca": { "relink": true, "expired": true } } }),
        );
        rig.events.lagged();
        let rows = rig.rows();
        assert_eq!(rows[0]["call"], json!("c1"));
        assert_eq!(
            (&rows[1]["kind"], &rows[1]["call"]),
            (&json!("relink"), &Value::Null)
        );
    }

    #[test]
    fn act_titles_follow_the_table_else_the_last_two_literal_segments() {
        for (target, title) in [
            ("desk/d1/chart/fib_retracement", "fib retracement"),
            ("desk/d1/chart/undo", "undo"),
            ("desk/d1/watches/add", "add alert"),
            ("desk/d1/watchlist/add", "add to watchlist"),
            ("desk/d1/series/add", "add comparison"),
            ("desk/d1/notes/add", "add note"),
            ("desk/d1/layout/add_pane", "layout add pane"),
            ("desk/d1/switch", "desk switch"),
            ("desks/new", "desks new"),
        ] {
            assert_eq!(act_title(target), title, "{target}");
        }
        for (target, acts_on) in [
            ("desk/d1/watches/add", true),
            ("desks/new", true),
            ("trading/taji_sim/draft/stage", false),
            ("link/prefer", false),
        ] {
            assert_eq!(acts(target), acts_on, "{target}");
        }
    }

    /// Over the wire: the agent token's 2xx desk write is one row; a 4xx and the window's
    /// own write are none; an unknown tag is `agent: null`.
    #[test]
    fn only_the_agents_2xx_desk_write_over_the_wire_makes_an_acted_row() {
        use super::super::tests::{AGENT, TOKEN, http, wire};
        let addr = wire(
            |req: Request| match req.path.as_str() {
                "/verb/desk/d1/watches/edit" => Reply::refusal(crate::wire::Code::BadAsk, "no"),
                _ => Reply::json(200, &json!({ "node": "desk/d1/watches" })),
            },
            Stamper::booted(),
        );
        let post = |path: &str, token: &str, chat: Option<&str>| {
            let chat = chat.map_or(String::new(), |tag| format!("x-taji-chat: {tag}\r\n"));
            http(
                addr,
                &format!(
                    "POST {path} HTTP/1.1\r\nHost: localhost\r\nx-taji-token: {token}\r\n{chat}Content-Length: 2\r\n\r\n{{}}"
                ),
            )
            .0
        };
        assert_eq!(
            post("/verb/desk/d1/watches/add", AGENT, Some("unknown")),
            200
        );
        assert_eq!(post("/verb/desk/d1/watches/edit", AGENT, None), 400);
        assert_eq!(post("/verb/desk/d1/watches/add", TOKEN, None), 200);
        let (status, body) = http(
            addr,
            &format!(
                "GET /read/events HTTP/1.1\r\nHost: localhost\r\nx-taji-token: {TOKEN}\r\n\r\n"
            ),
        );
        assert_eq!(status, 200);
        let body: Value = serde_json::from_str(&body).unwrap();
        let rows = body["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(
            (
                &rows[0]["kind"],
                &rows[0]["title"],
                &rows[0]["agent"],
                &rows[0]["node"]
            ),
            (
                &json!("acted"),
                &json!("add alert"),
                &Value::Null,
                &json!("desk/d1/watches")
            )
        );
    }

    #[test]
    fn a_client_header_is_told_as_a_label_marked_by_the_adapter_its_name_holds() {
        let told = |json: &str| {
            let header: String =
                percent_encoding::utf8_percent_encode(json, percent_encoding::NON_ALPHANUMERIC)
                    .to_string();
            ClientRef::told(&header)
        };
        let mark = |name: &str| {
            told(&json!({ "session": "s1", "name": name }).to_string())
                .expect("told")
                .mark
        };
        assert_eq!(mark("claude-code"), Some("claude".into()));
        assert_eq!(mark("Cursor-VSCode"), Some("cursor".into()));
        assert_eq!(mark("zed"), None);
        let full = told(
            &json!({ "session": "s1", "name": "zed", "version": "1.2", "title": "Zed" })
                .to_string(),
        );
        assert_eq!(
            full,
            Some(ClientRef {
                session: "s1".into(),
                name: "zed".into(),
                version: Some("1.2".into()),
                title: Some("Zed".into()),
                mark: None,
            })
        );
        for bad in [
            json!({ "session": "s1", "name": "" }).to_string(),
            json!({ "session": "", "name": "zed" }).to_string(),
            json!({ "name": "zed" }).to_string(),
            json!({ "session": "s1", "name": "x".repeat(1024) }).to_string(),
            "not json".into(),
        ] {
            assert_eq!(told(&bad), None, "{bad}");
        }
        assert_eq!(ClientRef::told("%FF%FE"), None, "not UTF-8");
    }

    /// Over the wire: an outside client's desk writes list on `agent/clients/<desk>`
    /// by session, newest first, framed; a panel chat's write, a desk-less one and
    /// a malformed header list nowhere; an act's Undo lasts while its frame is the desk's newest.
    #[test]
    fn an_outside_clients_desk_writes_over_the_wire_list_by_session_newest_first() {
        use super::super::tests::{AGENT, TOKEN, http, wire};
        let changes = Stamper::booted();
        let stamper = changes.clone();
        let addr = wire(
            move |req: Request| match req.path.as_str() {
                "/verb/desk/d1/chart/add_indicator" => {
                    let seq = stamper.send(ModelEvent::Changed {
                        path: "desk/d1/undo".into(),
                    });
                    Reply::json(200, &json!({ "node": "desk/d1/chart", "seq": seq }))
                }
                "/verb/desks/new" => Reply::json(200, &json!({ "desk": "d9" })),
                _ => Reply::json(200, &json!({ "node": "desk/d1/watches" })),
            },
            changes.clone(),
        );
        let header = |session: &str, name: &str| {
            let told = json!({ "session": session, "name": name, "version": "2.1", "title": null });
            percent_encoding::utf8_percent_encode(
                &told.to_string(),
                percent_encoding::NON_ALPHANUMERIC,
            )
            .to_string()
        };
        let post = |path: &str, headers: &str| {
            http(
                addr,
                &format!(
                    "POST {path} HTTP/1.1\r\nHost: localhost\r\nx-taji-token: {AGENT}\r\n{headers}Content-Length: 2\r\n\r\n{{}}"
                ),
            )
            .0
        };
        let get = |path: &str, token: &str| {
            let (status, body) = http(
                addr,
                &format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nx-taji-token: {token}\r\n\r\n"),
            );
            (
                status,
                serde_json::from_str::<Value>(&body).unwrap_or(Value::Null),
            )
        };
        let claude = format!("x-taji-client: {}\r\n", header("a", "claude-code"));
        let zed = format!("x-taji-client: {}\r\n", header("b", "zed"));
        let mut rx = changes.subscribe();

        assert_eq!(post("/verb/desk/d1/chart/add_indicator", &claude), 200);
        let framed: Vec<String> = std::iter::from_fn(|| rx.try_recv().ok())
            .filter_map(|Stamped(_, event)| match event {
                ModelEvent::Changed { path } => Some(path),
                _ => None,
            })
            .collect();
        assert!(
            framed.iter().any(|path| path == "agent/clients/d1"),
            "{framed:?}"
        );
        assert_eq!(post("/verb/desk/d1/watches/add", &zed), 200);
        assert_eq!(post("/verb/desk/d1/watches/add", &claude), 200);
        assert_eq!(
            post(
                "/verb/desk/d1/watches/add",
                &format!("{claude}x-taji-chat: s1\r\n")
            ),
            200
        );
        assert_eq!(post("/verb/desks/new", &zed), 200);
        assert_eq!(post("/verb/desks/order", &zed), 200);
        assert_eq!(
            post("/verb/desk/d1/watches/add", "x-taji-client: %ZZ\r\n"),
            200
        );

        let (status, d1) = get("/read/agent/clients/d1", TOKEN);
        assert_eq!(status, 200);
        let sessions: Vec<_> = (d1.as_array().expect("rows").iter())
            .map(|one| {
                (
                    one["session"].clone(),
                    one["mark"].clone(),
                    one["acts"].as_array().unwrap().len(),
                )
            })
            .collect();
        assert_eq!(
            sessions,
            [
                (json!("a"), json!("claude"), 2),
                (json!("b"), Value::Null, 1)
            ],
            "{d1}"
        );
        let acts = &d1[0]["acts"];
        assert_eq!(
            (
                &acts[0]["title"],
                &acts[1]["title"],
                &d1[0]["version"],
                &d1[0]["title"]
            ),
            (
                &json!("add alert"),
                &json!("add indicator"),
                &json!("2.1"),
                &Value::Null
            )
        );
        assert!(acts[0]["seq"].as_u64() > acts[1]["seq"].as_u64(), "{acts}");
        assert!(acts[1]["undo"].is_object(), "{acts}");
        assert_eq!(
            get("/read/agent/clients/d9", TOKEN).1[0]["session"],
            json!("b")
        );
        assert_eq!(get("/read/agent/clients/d2", TOKEN).1, json!([]));

        let (_, log) = get("/read/events", TOKEN);
        let rows = log["rows"].as_array().expect("rows");
        let row = |i: usize| (&rows[i]["desk"], &rows[i]["client"]["session"]);
        assert_eq!(rows.len(), 7, "{log}");
        assert_eq!(row(3), (&json!("d1"), &Value::Null), "a panel chat's act");
        assert_eq!(row(4), (&json!("d9"), &json!("b")), "desks/new");
        assert_eq!(row(5), (&Value::Null, &json!("b")), "desks/order");
        assert_eq!(row(6), (&json!("d1"), &Value::Null), "malformed");

        let _ = changes.send(ModelEvent::Changed {
            path: "desk/d1/undo".into(),
        });
        let (_, d1) = get("/read/agent/clients/d1", TOKEN);
        assert_eq!(d1[0]["acts"][1]["undo"], Value::Null, "a later undo frame");

        assert_eq!(
            get("/read/agent/clients/d1", AGENT).0,
            get("/read/agent/chats/d1", AGENT).0,
            "admitted as agent/chats is"
        );
    }
}
