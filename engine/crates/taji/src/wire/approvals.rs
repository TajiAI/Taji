//! The agent's acts a row's gate holds, and its arms and resumes of an
//! strategy that only your approval lets through
//! ([`super::strategies::parked`]), parked until a person approves or
//! declines them. In memory, one per kernel: a restart drops every one, and
//! nothing it held is sent.

use crate::wire::Code;
use std::sync::Mutex;

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};
use taji_brokerage::intent::{Exec, Instrument, OrderKind, Tif};
use taji_brokerage::{EquitySession, InstrumentClass, calendar, fill};
use taji_plugin::Scope;
use taji_trading::{Draft, Known, ModelEvent, PaneRef};
use uuid::Uuid;

use super::Reply;
use super::events::ClientRef;
use super::routes::Gate;
use super::ws::Stamper;
use crate::agent::ChatRef;
use crate::badge::Sourced;
use crate::trading::stakes::Stakes;

/// How long a parked act waits for a person, in seconds.
pub const APPROVAL_LIFE: i64 = 60 * 60;

/// When an act can no longer be approved, and what ended then.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ends {
    /// The Unix second from which it is refused.
    pub at: i64,
    what: &'static str,
}

impl Ends {
    /// Those of an act shown at `now`: [`APPROVAL_LIFE`], or sooner where the
    /// session of the `order` it places ends, past which it would be sent into
    /// another.
    #[must_use]
    pub fn of(order: Option<&OrderKind>, now: i64) -> Self {
        let life = Self {
            at: now + APPROVAL_LIFE,
            what: "An hour passed",
        };
        (order.and_then(|kind| Self::session(kind, now)))
            .filter(|session| session.at < life.at)
            .unwrap_or(life)
    }

    /// Why an act shown is not sent, `answered` (`approved`, `allowed`) too late.
    #[must_use]
    pub fn missed(self, answered: &str) -> String {
        format!("{} before this was {answered}; nothing was sent", self.what)
    }

    /// The first end after `now` of the session `kind` is for, its soonest
    /// leg's: `None` for a pair or a currency, which has none, and for an order that
    /// may wait past the session for its price or a rule.
    fn session(kind: &OrderKind, now: i64) -> Option<Self> {
        let auction = matches!(
            kind.entry(),
            Some(Exec::Moo | Exec::Loo(_) | Exec::Auction(_) | Exec::Moc | Exec::Loc(_))
        );
        let ruled = (kind.constraints())
            .is_some_and(|rules| !rules.activate.is_empty() || rules.activate_at.is_some());
        let waits = ruled || !matches!(kind.entry(), Some(Exec::Market | Exec::Mtl));
        let rests = matches!(
            kind.tif(),
            Tif::Gtc | Tif::Gtd(_) | Tif::EndOfWeek | Tif::EndOfMonth | Tif::NextEndOfMonth
        );
        if waits && rests && !auction {
            return None;
        }
        let now = jiff::Timestamp::from_second(now).ok()?;
        (taji_trading::order_legs(kind).into_iter())
            .filter_map(|(on, _)| Self::on(on, kind, now))
            .min_by_key(|ends| ends.at)
    }

    /// [`Self::session`] of `kind` on `instrument` alone.
    fn on(instrument: &Instrument, kind: &OrderKind, now: jiff::Timestamp) -> Option<Self> {
        let (class, symbol) = (instrument.class(), instrument.id());
        let option = match class {
            InstrumentClass::Equity => false,
            InstrumentClass::Option => true,
            InstrumentClass::Future | InstrumentClass::FutureOption => {
                let at = fill::expires_at(class, Tif::Day, now)?.as_second();
                let what = "The futures session ended";
                return Some(Self { at, what });
            }
            _ => return None,
        };
        let us = |date| calendar::us_session(class, &symbol, date);
        let extended = |date| match option {
            true => calendar::option_extended(&symbol, date),
            false => calendar::extended(calendar::SessionCalendar::UsEquities, date),
        };
        type End<'a> = &'a dyn Fn(jiff::civil::Date) -> Option<jiff::Timestamp>;
        let (what, end): (_, End<'_>) = match (kind.entry(), kind.session()) {
            (Some(Exec::Moo | Exec::Loo(_) | Exec::Auction(_)), _) => {
                ("The open passed", &|date| Some(us(date)?.open))
            }
            (Some(Exec::Moc | Exec::Loc(_)), _) => {
                ("The close passed", &|date| Some(us(date)?.close))
            }
            (_, EquitySession::Regular) => ("Regular hours ended", &|date| Some(us(date)?.close)),
            (_, EquitySession::Pre) => ("Pre-market ended", &|date| Some(us(date)?.open)),
            (_, EquitySession::H24) if !option => ("The 24-hour session ended", &|date| {
                Some(calendar::h24(date)?.1)
            }),
            (_, EquitySession::Extended | EquitySession::H24 | EquitySession::Post) => {
                ("Extended hours ended", &|date| Some(extended(date)?.1))
            }
        };
        let today = now.in_tz("America/New_York").ok()?.date();
        let at = (today.series(jiff::ToSpan::day(1)).take(14))
            .filter_map(end)
            .find(|end| *end > now)?;
        Some(Self {
            at: at.as_second(),
            what,
        })
    }
}

/// The most acts one account holds pending; the next is 429 `approvals_full`.
const PENDING_MAX: usize = 20;

/// Where an approval stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "ApprovalState")]
pub enum State {
    /// Waiting for a person.
    Pending,
    /// Approved and being sent.
    Approved,
    /// Sent; `result` holds its answer.
    Done,
    /// Refused by a person, its order taken into their ticket too, or withdrawn by the agent.
    Declined,
    /// Still pending at `expires_at`: never sent, and `result` says what ended.
    Expired,
}

/// An act the agent's token asked for that a row's gate holds for a person.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "Approval")]
pub struct Served<'a> {
    #[serde(flatten)]
    approval: &'a Approval,
    /// Whether `approvals/<id>/edit` would take its order as it stands, into a ticket that holds none.
    editable: bool,
}

impl<'a> From<&'a Approval> for Served<'a> {
    fn from(approval: &'a Approval) -> Self {
        Self {
            approval,
            editable: approval.order_unsent().is_ok(),
        }
    }
}

/// What is held of a [`Served`] approval.
#[derive(Clone, Serialize, JsonSchema)]
pub struct Approval {
    /// The approval's id, a UUID.
    #[schemars(with = "String")]
    id: Uuid,
    /// The held verb's target.
    route: String,
    /// What the verb is sent with, any verb's body: a `link` verb's only its `venue`, `provider`, `env`, `live`, `hours` and `approved`, `link/prefer`'s its `kind`, `class`, `product` and `value`, `link/account/alias`'s its `id` and `alias`, a strategy's `arm` its `digest` and its `resume` `{}`, every other field being sent on approval but never read back.
    body: Value,
    /// The route and body approving sends.
    #[serde(skip)]
    sent: (String, Value),
    /// The scope that parked it, the one its approval sends it under.
    #[serde(skip)]
    scope: Scope,
    /// The account handle it acts on, `null` for none.
    account: Option<String>,
    /// The `summary` without its ` on <account>`: the act's words then, as in the `summary`, any `: <reaches>`; for a card that draws the account apart.
    act: String,
    /// The act in the ticket's words then ` on <account>` for an order, a link verb's act and its venue or provider and env, `<act> on <account>` for any other verb, a withdrawal's then `: withdraws <exit>; …; leaves <n> <symbol> share[s] bare`.
    summary: String,
    /// The `preview` answer of the order it places, `null` where that was refused; a strategy's `arm` its whole arm form (`StrategyForm`, whose `lines` are what you approve), its `resume` its row (`Strategy`); `null` for any other verb.
    preview: Value,
    state: State,
    /// The Unix second it parked.
    parked_at: i64,
    /// The Unix second from which it can no longer be approved: an hour after it parked, or sooner the end of its order's session.
    expires_at: i64,
    /// Why nothing is sent once `expires_at` passes: what ended then.
    missed: String,
    /// The scope that approved or declined it.
    by: Option<Scope>,
    /// The sent verb's answer, a refusal at the last moment included; an expired one's, why nothing was sent.
    result: Option<ApprovalResult>,
    /// What it puts at stake, in the person's words: its verb, one sentence, its figures and labelled rows.
    stakes: Stakes,
    /// The chat that parked it, else `null`; `null` for a pane's.
    agent: Option<ChatRef>,
    /// The outside agent that parked it, by what it calls itself: a label, never a grant. `null` for a chat's, a pane's or one that told no name.
    client: Option<ClientRef>,
    /// The pane that asked it, a pane's `draft/place`; else `null`.
    pane: Option<PaneRef>,
    /// The item the order it places trades, a spread's its `spread:` one, for a live quote beside it; `null` for any act that places none.
    item: Option<String>,
    /// Why the act waits for the user, one sentence: for a live account,
    /// a gated act, or a pane's place, which always waits.
    why: String,
    /// Each Desk custom, with its badge as of the park, and each written
    /// plugin version, with the hosts it reaches, the agent that asks read
    /// since its own last order, oldest first; empty for none and for any act
    /// but an order.
    origin: Vec<Sourced>,
    /// When it went final: listed for an hour after, then forgotten.
    #[serde(skip)]
    ended_at: Option<i64>,
    /// The strategy key an arm or resume acts on: one waits per key.
    #[serde(skip)]
    key: Option<String>,
    /// The one instrument it places, as `trading/<acct>/awaiting` lists it.
    #[serde(skip)]
    awaiting: Option<AwaitingOrder>,
    /// The order it asks for, which a repeat asks again.
    #[serde(skip)]
    ask: Option<Ask>,
    /// Where the order a `draft/place` asks for is, `None` for any other act.
    #[serde(skip)]
    order: Option<OrderAt>,
}

/// Where the order of a `draft/place` not on its way is: in one place at every moment.
#[derive(Clone)]
pub enum OrderAt {
    /// Here, in no ticket.
    Card(Box<Draft>),
    /// Leaving for the ticket: neither sent, declined nor expired until that answers.
    Moving,
    /// In the ticket while it holds this `rev`.
    Ticket(Uuid),
}

/// What [`super::DRAFT_SEAT_BUILT`] makes the user's own draft.
#[derive(Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Seating {
    /// An order no ticket holds, into an empty one.
    Order(Box<Draft>),
    /// The draft the ticket holds under this `rev`.
    Rev(Uuid),
}

/// Which order a held place asks for, so asking for it again is one approval.
#[derive(Clone)]
pub struct Ask {
    intent_id: Option<Uuid>,
    /// [`super::asked`] of its body.
    asked: Uuid,
    /// Whether `asked` is a staged draft's `rev`: one order, whatever `intent_id` names it.
    staged: bool,
}

impl Ask {
    /// The order `body` asks for, `None` where it names neither an `intent_id` nor a `rev`.
    #[must_use]
    pub fn of(body: &Value) -> Option<Self> {
        let id = |field: &str| body[field].as_str()?.parse::<Uuid>().ok();
        let (intent_id, rev) = (id("intent_id"), id("rev"));
        intent_id.or(rev)?;
        Some(Self {
            intent_id,
            asked: super::asked(body),
            staged: rev.is_some(),
        })
    }
}

/// Each pending approval on an account that places one instrument, oldest first.
#[derive(Serialize, JsonSchema)]
pub struct AwaitingOrders {
    pub rows: Vec<AwaitingOrder>,
}

/// A pending approval's order on one instrument, as a chart draws it.
#[derive(Clone, Serialize, JsonSchema)]
pub struct AwaitingOrder {
    /// The approval's id.
    #[schemars(with = "String")]
    pub approval: Uuid,
    /// Its item, as `trading/<acct>/orders` rows spell it (`equity:AAPL`).
    pub symbol: String,
    pub side: AwaitingSide,
    /// How many it orders: shares, contracts or coins.
    pub qty: rust_decimal::Decimal,
    pub order_type: super::OrderType,
    /// The limit, else the stop; `null` for a market order.
    pub price: Option<rust_decimal::Decimal>,
    /// Each exit's stop, tranche order.
    pub stops: Vec<rust_decimal::Decimal>,
    /// Each exit's take, tranche order.
    pub takes: Vec<rust_decimal::Decimal>,
    /// The staged draft a `draft/place` names; `null` for any other.
    #[schemars(with = "Option<String>")]
    pub draft_rev: Option<Uuid>,
}

/// An awaiting order's side.
#[derive(Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AwaitingSide {
    Buy,
    Sell,
}

/// What `trading/<acct>/awaiting` lists of an order `kind` a parked act
/// places, `draft_rev` the draft a `draft/place` names: `None` for a spread,
/// an exit pair with no entry and an entry the wire's `OrderType` does not
/// word.
#[must_use]
pub fn awaiting(kind: &OrderKind, draft_rev: Option<Uuid>) -> Option<AwaitingOrder> {
    use super::OrderType;
    use taji_brokerage::intent::{Exec, Side};
    let OrderKind::Order {
        side, qty, entry, ..
    } = kind
    else {
        return None;
    };
    let (order_type, price) = match *entry.as_ref()? {
        Exec::Limit(p) => (OrderType::Limit, Some(p)),
        Exec::Stop(p) => (OrderType::Stop, Some(p)),
        Exec::StopLimit { limit, .. } => (OrderType::StopLimit, Some(limit)),
        Exec::Market => (OrderType::Market, None),
        Exec::TrailingStop(_) => (OrderType::TrailingStop, None),
        Exec::Moo => (OrderType::Moo, None),
        Exec::Moc => (OrderType::Moc, None),
        Exec::Loo(p) => (OrderType::Loo, Some(p)),
        Exec::Loc(p) => (OrderType::Loc, Some(p)),
        _ => return None,
    };
    Some(AwaitingOrder {
        approval: Uuid::nil(),
        symbol: kind.item().to_string(),
        side: match side {
            Side::Buy => AwaitingSide::Buy,
            Side::Sell => AwaitingSide::Sell,
        },
        qty: *qty,
        order_type,
        price,
        stops: kind.tranches().iter().map(|t| t.stop.price).collect(),
        takes: kind.tranches().iter().filter_map(|t| t.take).collect(),
        draft_rev,
    })
}

/// What an approved verb answered.
#[derive(Clone, Serialize, JsonSchema)]
pub struct ApprovalResult {
    /// The verb's HTTP status.
    pub status: u16,
    /// The verb's answer, any verb's: its JSON, else its text.
    pub body: Value,
}

impl From<&Reply> for ApprovalResult {
    fn from(reply: &Reply) -> Self {
        Self {
            status: reply.status,
            body: serde_json::from_slice::<Value>(&reply.body)
                .unwrap_or_else(|_| String::from_utf8_lossy(&reply.body).into()),
        }
    }
}

/// Every approval pending and each that went final in the last hour, in the order they parked.
#[derive(Serialize, JsonSchema)]
pub struct ApprovalList<'a>(pub Vec<Served<'a>>);

/// What a parked act holds: its route, the body it is sent with, the account
/// it acts on and what the card shows of it.
pub struct Parked<'a> {
    pub route: String,
    pub body: Value,
    /// The route and body approving sends in place of the act's own: the order a `draft/place` states, as built.
    pub sent: Option<(String, Value)>,
    pub account: Option<String>,
    pub act: String,
    pub summary: String,
    pub preview: Value,
    pub stakes: Stakes,
    /// The chat that parked it ([`crate::agent::Agent::tagged`]), else `None`.
    pub agent: Option<ChatRef>,
    /// The outside client that parked it ([`ClientRef::told`]), else `None`.
    pub client: Option<ClientRef>,
    /// The pane that asked it, else `None`.
    pub pane: Option<PaneRef>,
    /// The item of the order it places, else `None`.
    pub item: Option<String>,
    pub why: String,
    /// What the agent read before it, [`Approval`]'s `origin`: called only as the approval is added, so a repeat or a refusal takes none of it.
    pub origin: &'a dyn Fn() -> Vec<Sourced>,
    /// The scope of the request that parked it.
    pub scope: Scope,
    /// The strategy key an arm or resume acts on, else `None`.
    pub key: Option<String>,
    /// The order it places, a close's or a reverse's market order with them, whose session may end it ([`Ends::of`]), else `None`.
    pub order: Option<OrderKind>,
    /// The one instrument it places (`awaiting`), else `None`.
    pub awaiting: Option<AwaitingOrder>,
    /// The order it asks for, else `None`.
    pub ask: Option<Ask>,
    /// [`Approval`]'s `order`.
    pub held: Option<OrderAt>,
}

/// Why an act `gate` held on `target` is the user's, in one sentence: `live`
/// whether the account it acts on is live, `None` where it names none.
#[must_use]
pub fn why(gate: Gate, target: &str, live: Option<bool>) -> &'static str {
    match (gate, live) {
        (Gate::Policy | Gate::Protective, Some(true)) => "Approvals are on for this live account.",
        (Gate::Policy | Gate::Protective, Some(false)) => "Approvals are on for this account.",
        (Gate::Policy | Gate::Protective, None) => {
            "An order that names no account waits for your approval."
        }
        (Gate::Hand, _) => "Letting the router pick a live account is yours to approve.",
        (Gate::Always, _) if target.starts_with("trading/") => {
            "Acting on an order Taji did not place is yours to approve."
        }
        _ if target.starts_with("link/vault/") => "The vault's settings are yours to change.",
        _ if target.starts_with("link/") => "Links and their settings are yours to approve.",
        _ if target.starts_with("agent/") => "Connecting an agent is yours to approve.",
        _ if target == "ui/settings/set" => "This setting is yours to change.",
        _ if target.contains("/watches/") => {
            "An alert that starts your agent when it fires is yours to approve."
        }
        _ => "This act is yours to approve.",
    }
}

/// Why a pane's place is the user's: it always waits, whatever the account.
#[must_use]
pub fn pane_why(pane: &PaneRef) -> String {
    format!(
        "Asked from {}'s pane. A pane's order always waits for you.",
        pane.who()
    )
}

/// What a parked verb answers, 202.
#[derive(Serialize, JsonSchema)]
pub struct Awaiting {
    /// Its id at `read/approvals/<id>`.
    pub approval: Uuid,
    /// The Unix second from which it can no longer be approved: an hour after it parked, or sooner the end of its order's session.
    pub expires_at: i64,
    /// Whether a page holds `/ws/live` open to approve it in.
    pub window: bool,
    /// What the card shows of it, the approval's `summary`.
    pub summary: String,
}

impl Awaiting {
    fn of(approval: &Approval, window: bool) -> Self {
        Self {
            approval: approval.id,
            expires_at: approval.expires_at,
            window,
            summary: approval.summary.clone(),
        }
    }
}

/// A verb that may wait for approval: its own answer when sent, else the
/// parked act awaiting the user.
// Each half is serialized by its own builder.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "{T}OrAwaiting")]
pub enum SentOrAwaiting<T> {
    Sent(T),
    Awaiting(Awaiting),
}

pub struct Approvals {
    held: Mutex<Vec<Approval>>,
    changes: Stamper,
}

impl Approvals {
    #[must_use]
    pub fn new(changes: Stamper) -> Self {
        Self {
            held: Mutex::new(Vec::new()),
            changes,
        }
    }

    /// Framed `changed approvals`, and `changed agent`: a chat waiting on a
    /// parked act reads `asking` (`parked_by`); and `changed
    /// trading/<acct>/awaiting` for each account the changed acts name.
    fn changed<'a>(&self, accounts: impl IntoIterator<Item = &'a Option<String>>) {
        for path in ["approvals", "agent"] {
            self.changes.send(ModelEvent::Changed { path: path.into() });
        }
        let mut framed = Vec::new();
        for account in accounts.into_iter().flatten() {
            if !framed.contains(account) {
                framed.push(account.clone());
                let path = format!("trading/{account}/awaiting");
                self.changes.send(ModelEvent::Changed { path });
            }
        }
    }

    /// The summary of the oldest act the chat `session` parked that is still
    /// pending at `now`, `None` with none.
    pub fn parked_by(&self, session: &str, now: i64) -> Option<String> {
        (self.lock(now).iter())
            .find(|a| {
                a.state == State::Pending && a.agent.as_ref().is_some_and(|c| c.session == session)
            })
            .map(|a| a.summary.clone())
    }

    /// Under the lock, at `now`: each pending act past its life expired and
    /// each final an hour ago forgotten, but one whose order is
    /// [`OrderAt::Moving`]. The accounts of those that expired.
    fn settle(held: &mut Vec<Approval>, now: i64) -> Vec<Option<String>> {
        let mut expired = Vec::new();
        for approval in held.iter_mut().filter(|a| !a.moving()) {
            if approval.state == State::Pending && now >= approval.expires_at {
                approval.state = State::Expired;
                let missed = Reply::refusal(Code::State, &approval.missed);
                approval.result = Some(ApprovalResult::from(&missed));
                approval.ended_at = Some(approval.expires_at);
                expired.push(approval.account.clone());
            }
        }
        held.retain(|a| a.moving() || a.ended_at.is_none_or(|ended| now - ended < APPROVAL_LIFE));
        expired
    }

    /// `held` settled at `now`, framed when that expired any.
    fn lock(&self, now: i64) -> std::sync::MutexGuard<'_, Vec<Approval>> {
        let mut held = self.held.lock().expect("never poisoned");
        let expired = Self::settle(&mut held, now);
        if !expired.is_empty() {
            self.changed(&expired);
        }
        held
    }

    /// What asking for an order again on `route` is answered at `now`
    /// ([`again`]), `None` for one no approval holds.
    pub fn again(&self, route: &str, ask: &Ask, window: bool, now: i64) -> Option<Reply> {
        again(&self.lock(now), route, ask, window)
    }

    /// The order the last approval of what `ask` asks for sent, and its account.
    pub fn sent(&self, route: &str, ask: &Ask, now: i64) -> Option<(Uuid, String)> {
        let held = self.lock(now);
        let same = |a: &&Approval| {
            a.route == route && (a.ask.as_ref()).is_some_and(|held| held.asked == ask.asked)
        };
        held.iter()
            .rev()
            .filter(same)
            .find_map(Approval::order_sent)
    }

    /// 202 [`Awaiting`]; [`again`]'s answer where its order was asked for
    /// already; 409 `busy` while an act on its strategy key is pending, or 429
    /// `approvals_full` while its account holds [`PENDING_MAX`] pending, or a
    /// pane's plugin one.
    pub fn park(&self, parked: Parked<'_>, window: bool, now: i64) -> Reply {
        let mut held = self.lock(now);
        if let Some(ask) = &parked.ask
            && let Some(answered) = again(&held, &parked.route, ask, window)
        {
            return answered;
        }
        if let Some(key) = &parked.key
            && (held.iter()).any(|a| a.state == State::Pending && a.key.as_ref() == Some(key))
        {
            return Reply::refusal(
                Code::Busy,
                format_args!("an arm or resume of {key} already waits for your approval"),
            );
        }
        // The kernel knows the plugin, not the pane instance: one pending place per plugin.
        if let Some(pane) = &parked.pane
            && (held.iter()).any(|a| {
                a.state == State::Pending
                    && a.pane.as_ref().is_some_and(|p| p.plugin == pane.plugin)
            })
        {
            return Reply::refusal(
                Code::ApprovalsFull,
                format_args!("{} already has an order waiting for you", pane.who()),
            );
        }
        let pending = (held.iter())
            .filter(|a| a.state == State::Pending && a.account == parked.account)
            .count();
        if pending >= PENDING_MAX {
            return Reply::refusal(
                Code::ApprovalsFull,
                format_args!(
                    "{pending} of the agent's acts already wait for approval here; approving or \
                     declining one makes room"
                ),
            );
        }
        let id = taji_types::ids::mint("approval");
        let ends = Ends::of(parked.order.as_ref(), now);
        let approval = Approval {
            id,
            body: shown(&parked.route, &parked.body),
            sent: (parked.sent).unwrap_or_else(|| (parked.route.clone(), parked.body)),
            route: parked.route,
            scope: parked.scope,
            account: parked.account,
            act: parked.act,
            summary: parked.summary,
            preview: parked.preview,
            stakes: parked.stakes,
            state: State::Pending,
            parked_at: now,
            expires_at: ends.at,
            missed: ends.missed("approved"),
            by: None,
            result: None,
            client: parked.client.filter(|_| parked.pane.is_none()),
            agent: parked.agent.filter(|_| parked.pane.is_none()),
            pane: parked.pane,
            item: parked.item,
            why: parked.why,
            origin: (parked.origin)(),
            ended_at: None,
            key: parked.key,
            awaiting: (parked.awaiting).map(|order| AwaitingOrder {
                approval: id,
                ..order
            }),
            ask: parked.ask,
            order: parked.held,
        };
        let answer = Awaiting::of(&approval, window);
        let account = approval.account.clone();
        held.push(approval);
        drop(held);
        self.changed([&account]);
        Reply::of(202, &answer)
    }

    /// `pending` to `approved` once, then the act sent by `send(route,
    /// body, scope)` under the scope that parked it, and its answer, which is this one's, kept as `result`.
    pub fn approve(
        &self,
        id: &str,
        by: Scope,
        now: i64,
        send: impl FnOnce(&str, &Value, Scope) -> Reply,
    ) -> Reply {
        let ((route, body), scope, account) = {
            let mut held = self.lock(now);
            let approval = match pending(&mut held, id) {
                Ok(approval) => approval,
                Err(refused) => return refused,
            };
            approval.state = State::Approved;
            approval.by = Some(by);
            (
                approval.sent.clone(),
                approval.scope,
                approval.account.clone(),
            )
        };
        self.changed([&account]);
        let reply = send(&route, &body, scope);
        let result = ApprovalResult::from(&reply);
        if let Some(approval) =
            (self.held.lock().expect("never poisoned").iter_mut()).find(|a| a.id.to_string() == id)
        {
            approval.state = State::Done;
            approval.result = Some(result);
            approval.ended_at = Some(now);
        }
        self.changed([&account]);
        reply
    }

    /// `pending` to `declined` by `by`: the person's no, or the agent's
    /// withdrawal. 200 the approval.
    pub fn decline(&self, id: &str, by: Scope, now: i64) -> Reply {
        let mut held = self.lock(now);
        let approval = match pending(&mut held, id) {
            Ok(approval) => approval,
            Err(refused) => return refused,
        };
        approval.state = State::Declined;
        approval.by = Some(by);
        approval.ended_at = Some(now);
        let answer = Reply::of(200, &Served::from(&*approval));
        let account = approval.account.clone();
        drop(held);
        self.changed([&account]);
        answer
    }

    /// The order of a `draft/place` waiting, declined, expired or refused, put
    /// in the ticket as the user's own by `seat(route, body, scope)`, which
    /// ends one waiting as `declined`. Refused, it stands as it was. Its order's
    /// session goes out of it once that has ended. 200 the approval.
    pub fn edit(
        &self,
        id: &str,
        by: Scope,
        now: i64,
        seat: impl FnOnce(&str, &Value, Scope) -> Reply,
    ) -> Reply {
        let (route, at, seating) = {
            let mut held = self.lock(now);
            let Some(approval) = held.iter_mut().find(|a| a.id.to_string() == id) else {
                return unknown(id);
            };
            let (account, mut seating) = match approval.order_unsent() {
                Ok(held) => held,
                Err(refused) => return refused,
            };
            if let Seating::Order(order) = &mut seating {
                let session = Ends::session(&order.kind(), approval.parked_at);
                if session.is_some_and(|ends| ends.at <= now) {
                    order.session = None;
                }
            }
            let route = format!("trading/{account}/{}", super::DRAFT_SEAT_BUILT);
            (route, approval.order.replace(OrderAt::Moving), seating)
        };
        let seated = seat(&route, &json!(seating), by);
        let rev = (serde_json::from_slice::<Value>(&seated.body).ok())
            .filter(|_| seated.status == 200)
            .and_then(|body| body["rev"].as_str()?.parse().ok());
        let mut held = self.held.lock().expect("never poisoned");
        let Some(approval) = held.iter_mut().find(|a| a.id.to_string() == id) else {
            return seated;
        };
        let Some(rev) = rev else {
            approval.order = at;
            return seated;
        };
        approval.order = Some(OrderAt::Ticket(rev));
        if approval.state == State::Pending {
            approval.state = State::Declined;
            approval.by = Some(by);
            approval.ended_at = Some(now);
        }
        let answer = Reply::of(200, &Served::from(&*approval));
        let account = approval.account.clone();
        drop(held);
        self.changed([&account]);
        answer
    }

    /// Every pending act and each final in the last hour, or the one `id`
    /// names (404 `no_approval`).
    pub fn read(&self, id: Option<&str>, now: i64) -> Reply {
        let held = self.lock(now);
        match id {
            None => Reply::of(200, &ApprovalList(held.iter().map(Served::from).collect())),
            Some(id) => (held.iter()).find(|a| a.id.to_string() == id).map_or_else(
                || unknown(id),
                |approval| Reply::of(200, &Served::from(approval)),
            ),
        }
    }

    /// Each pending act on `account` that places one instrument, oldest first.
    pub fn awaiting(&self, account: &str, now: i64) -> Reply {
        let held = self.lock(now);
        let rows = (held.iter())
            .filter(|a| a.state == State::Pending && a.account.as_deref() == Some(account))
            .filter_map(|a| a.awaiting.clone())
            .collect();
        Reply::of(200, &AwaitingOrders { rows })
    }

    /// `GET /read/approvals[/<id>]`, `GET /read/trading/<acct>/awaiting` and `POST /verb/approvals/<id>/{approve,
    /// decline,edit}`, `send` the dispatch of the approved act or of the seat;
    /// `None` for any other request.
    pub fn route(
        &self,
        request: &super::Request,
        now: i64,
        send: impl FnOnce(&str, &Value, Scope) -> Reply,
    ) -> Option<Reply> {
        // A verb's path is the target `admits` bound, query and all.
        let get = request.path.split('?').next().unwrap_or_default();
        match request.method.as_str() {
            "GET" if get == "/read/approvals" => Some(self.read(None, now)),
            "GET" if awaited(get).is_some() => Some(self.awaiting(awaited(get)?, now)),
            "GET" => Some(self.read(Some(get.strip_prefix("/read/approvals/")?), now)),
            "POST" => {
                let target = request.path.strip_prefix("/verb/approvals/")?;
                let (id, verb) = target.split_once('/')?;
                if !matches!(verb, "approve" | "decline" | "edit") {
                    return None;
                }
                if let Err(refused) = super::answers::ask::<super::answers::Nothing>(&request.body)
                {
                    return Some(refused);
                }
                Some(match verb {
                    "approve" => self.approve(id, request.scope, now, send),
                    "edit" => self.edit(id, request.scope, now, send),
                    _ => self.decline(id, request.scope, now),
                })
            }
            _ => None,
        }
    }
}

/// The account a `/read/trading/<acct>/awaiting` path names.
#[must_use]
pub fn awaited(path: &str) -> Option<&str> {
    let account = path
        .strip_prefix("/read/trading/")?
        .strip_suffix("/awaiting")?;
    (!account.is_empty() && !account.contains('/')).then_some(account)
}

/// The fields of a `link/**` act's body that hold no secret: the venue or
/// provider word, the env, a gateway's `live`, the vault's `hours` and a
/// row's `approved`.
const SHOWN: &[&str] = &["venue", "provider", "env", "live", "hours", "approved"];

/// What a link act's body shows beyond [`SHOWN`]: a keyed link's credential
/// fields are a plugin's to name, so these two acts' fields are named per route.
fn shown_fields(route: &str) -> &'static [&'static str] {
    match route {
        "link/prefer" => &["kind", "class", "product", "value"],
        "link/account/alias" => &["id", "alias"],
        _ => SHOWN,
    }
}

/// What the approvals read serves of a parked `body` on `route`, which the
/// page token reads: a `link/**` act's [`shown_fields`] alone, an
/// strategy's arm or resume its public body alone (`{digest}`, `{}`), any
/// other act's whole body.
fn shown(route: &str, body: &Value) -> Value {
    if super::strategies::asks(route) {
        let digest = (body.get("digest").cloned()).map(|digest| ("digest".to_string(), digest));
        return Value::Object(digest.into_iter().collect());
    }
    if !route.starts_with("link/") {
        return body.clone();
    }
    let fields = (body.as_object().into_iter().flatten())
        .filter(|(field, _)| shown_fields(route).contains(&field.as_str()))
        .map(|(field, value)| (field.clone(), value.clone()));
    Value::Object(fields.collect())
}

/// What asking again for the order `ask` names on `route` is answered: the
/// approval under its `intent_id`, else the one its staged draft waits on, is
/// being sent by or may have gone out by, as it stands: a retry never undoes a
/// no, nor asks for a second order. A no ends that ask and not the draft, and so
/// does a sent order its venue refused: a draft still there parks anew under a new
/// `intent_id`, and one gone is answered with the order that went
/// ([`Approvals::sent`]). An arm answered is over, for its plan is armed or it is not.
fn again(held: &[Approval], route: &str, ask: &Ask, window: bool) -> Option<Reply> {
    let named = |a: &&Approval| {
        let id = a.ask.as_ref().and_then(|held| held.intent_id);
        id.is_some() && id == ask.intent_id
    };
    let same = |a: &&Approval| {
        a.route == route && (a.ask.as_ref()).is_some_and(|held| held.asked == ask.asked)
    };
    let stands = |a: &&Approval| match (a.state, &a.result) {
        (State::Pending | State::Approved, _) => true,
        (State::Done, Some(sent)) => ask.intent_id.is_some() && sent.status >= 400 && !a.unsent(),
        _ => false,
    };
    let staged = || (held.iter()).find(|a| ask.staged && stands(a) && same(a));
    let found = held.iter().find(named).or_else(staged)?;
    let id = found.id;
    let said = |code: Code, why: String| Some(Reply::refusal(code, why));
    if !same(&found) {
        let why =
            format!("that intent_id is approval {id}'s, of other terms or on another account");
        return said(Code::IntentIdReused, why);
    }
    let ended = |became: &str| {
        let why = format!("approval {id} {became}; send a new intent_id to ask again");
        said(Code::State, why)
    };
    match (found.state, &found.result) {
        (State::Pending, _) => Some(Reply::of(202, &Awaiting::of(found, window))),
        (State::Approved, _) => {
            let why = format!("approval {id} is being sent; ask again once it answers");
            said(Code::InFlight, why)
        }
        // It may have gone out: said as it was answered, never as refused.
        (State::Done, Some(sent)) if sent.status >= 400 && !found.unsent() => {
            Some(Reply::of(sent.status, &sent.body))
        }
        (State::Done, Some(sent)) if sent.status < 400 => {
            let (order, account) = found.order_sent()?;
            Some(super::known(order, Known::Placed { account }))
        }
        (State::Done, _) => ended("was refused"),
        (State::Declined, _) => ended("was declined"),
        (State::Expired, _) => ended("expired"),
    }
}

impl Approval {
    /// The order it sent and its account; `None` where it sent none.
    fn order_sent(&self) -> Option<(Uuid, String)> {
        let sent = self.result.as_ref().filter(|sent| sent.status < 400)?;
        let order = sent.body["intent_id"].as_str()?.parse().ok()?;
        Some((order, self.account.clone()?))
    }

    /// Whether its order is on its way to the ticket.
    fn moving(&self) -> bool {
        matches!(self.order, Some(OrderAt::Moving))
    }

    /// Whether nothing went out for it, nor may have: waiting, ended by a no or
    /// its time, or refused, but for an order already going out under its id.
    fn unsent(&self) -> bool {
        match (self.state, &self.result) {
            (State::Pending | State::Declined | State::Expired, _) => true,
            (State::Done, Some(sent)) => {
                (400..500).contains(&sent.status) && sent.body["error"] != json!(Code::InFlight)
            }
            (State::Approved | State::Done, _) => false,
        }
    }

    /// Its account and the order [`Approvals::edit`] would seat there: refused where it holds none,
    /// for one sent or [`Self::moving`], and for one that walks its price, which no ticket shows.
    fn order_unsent(&self) -> Result<(&str, Seating), Reply> {
        let (Some(at), Some(account)) = (&self.order, &self.account) else {
            let why = format_args!("approval {} holds no order for a ticket", self.id);
            return Err(Reply::refusal(Code::BadAsk, why));
        };
        if !self.unsent() {
            return Err(self.stands());
        }
        let seating = match at {
            OrderAt::Moving => return Err(self.stands()),
            OrderAt::Ticket(rev) => Seating::Rev(*rev),
            OrderAt::Card(order) if order.chase.is_some() => {
                let why = "the order walks its price, which the ticket does not show";
                return Err(Reply::refusal(Code::BadAsk, why));
            }
            OrderAt::Card(order) => Seating::Order(order.clone()),
        };
        Ok((account, seating))
    }

    /// 409 `state`, the state it is in: an expired one's with what ended, one
    /// moving to the ticket so.
    fn stands(&self) -> Reply {
        let state = self.state;
        let word = json!(state);
        let word = word.as_str().unwrap_or_default();
        let (id, reason) = (
            self.id,
            match state {
                _ if self.moving() => "being moved to the ticket".to_string(),
                State::Expired => format!("{word}: {}", self.missed),
                _ => word.to_string(),
            },
        );
        let reason = format_args!("approval {id} is {reason}");
        Reply::refusal_with(Code::State, reason, json!({ "state": state }))
    }
}

/// The pending approval `id` names: 404 `no_approval`, or 409 `state`
/// ([`Approval::stands`]).
fn pending<'a>(held: &'a mut [Approval], id: &str) -> Result<&'a mut Approval, Reply> {
    let Some(approval) = held.iter_mut().find(|a| a.id.to_string() == id) else {
        return Err(unknown(id));
    };
    if approval.state != State::Pending || approval.moving() {
        return Err(approval.stands());
    }
    Ok(approval)
}

fn unknown(id: &str) -> Reply {
    Reply::refusal(Code::NoApproval, format_args!("no approval {id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trading::stakes;

    /// Each gate's sentence: the account's approvals (a live row's said so, an
    /// order naming none), the router's live pick, and the agent's acts that
    /// are always the user's by what they touch.
    #[test]
    fn each_gate_says_why_its_act_is_the_users() {
        use super::super::routes::Gate;
        let cases = [
            (
                Gate::Policy,
                "trading/orders/equity/place",
                Some(true),
                "Approvals are on for this live account.",
            ),
            (
                Gate::Policy,
                "trading/p1/plans/arm",
                Some(false),
                "Approvals are on for this account.",
            ),
            (
                Gate::Policy,
                "trading/orders/equity/place",
                None,
                "An order that names no account waits for your approval.",
            ),
            (
                Gate::Hand,
                "link/accounts/l1/approve",
                Some(true),
                "Letting the router pick a live account is yours to approve.",
            ),
            (
                Gate::Always,
                "link/vault/ttl",
                None,
                "The vault's settings are yours to change.",
            ),
            (
                Gate::Always,
                "link/venue/link",
                None,
                "Links and their settings are yours to approve.",
            ),
            (
                Gate::Always,
                "trading/p1/orders/cancel_all",
                None,
                "Acting on an order Taji did not place is yours to approve.",
            ),
            (
                Gate::Always,
                "agent/connect",
                None,
                "Connecting an agent is yours to approve.",
            ),
            (
                Gate::None,
                "ui/settings/set",
                None,
                "This setting is yours to change.",
            ),
        ];
        for (gate, target, live, said) in cases {
            assert_eq!(why(gate, target, live), said, "{gate:?} {target}");
        }
    }

    fn parked() -> Parked<'static> {
        Parked {
            route: "trading/taji_sim/draft/place".into(),
            body: json!({ "rev": 1 }),
            sent: None,
            account: Some("taji_sim".into()),
            act: "draft/place".into(),
            summary: "draft/place on taji_sim".into(),
            preview: Value::Null,
            stakes: stakes::of_act("trading/taji_sim/draft/place", &Value::Null, None, ""),
            agent: None,
            client: None,
            pane: None,
            item: None,
            why: "Approvals are on for this account.".into(),
            origin: &Vec::new,
            scope: Scope::Agent,
            key: None,
            order: None,
            awaiting: None,
            ask: None,
            held: None,
        }
    }

    fn body(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).expect("json")
    }

    /// Each link act the agent parks is read by its route and the fields that
    /// name what it does, never a secret, and its approval sends the body it
    /// parked with, unchanged.
    #[test]
    fn a_parked_link_act_is_read_without_its_secrets_and_sent_as_it_parked() {
        let t0 = 1_800_000_000;
        let cases = [
            (
                "link/venue/link",
                json!({ "venue": "acme", "env": "paper", "key": "PK-SECRET", "secret": "SK-SECRET" }),
                json!({ "venue": "acme", "env": "paper" }),
            ),
            (
                "link/prefer",
                json!({ "kind": "orders", "class": "equity", "value": "acme_paper_1234" }),
                json!({ "kind": "orders", "class": "equity", "value": "acme_paper_1234" }),
            ),
            (
                "link/prefer",
                json!({ "kind": "data", "product": "news", "value": ["edgar"] }),
                json!({ "kind": "data", "product": "news", "value": ["edgar"] }),
            ),
            (
                "link/account/alias",
                json!({ "id": "acme_paper_1234", "alias": "Swing", "key": "SECRET" }),
                json!({ "id": "acme_paper_1234", "alias": "Swing" }),
            ),
            ("link/vault/lock", json!({}), json!({})),
            ("link/venue/cancel", json!({}), json!({})),
            ("link/venue/redetect", json!({}), json!({})),
        ];
        for (route, asked, shown) in cases {
            let approvals = Approvals::new(Stamper::booted());
            let parked = Parked {
                route: route.into(),
                body: asked.clone(),
                account: None,
                act: route.into(),
                summary: route.into(),
                stakes: stakes::of_act(route, &asked, None, ""),
                why: "Links and their settings are yours to approve.".into(),
                ..parked()
            };
            let id = body(&approvals.park(parked, false, t0))["approval"]
                .as_str()
                .expect("an id")
                .to_string();
            for read in [approvals.read(None, t0), approvals.read(Some(&id), t0)] {
                let text = String::from_utf8(read.body).expect("utf-8");
                assert!(!text.contains("SECRET"), "{route}: {text}");
            }
            let read = body(&approvals.read(Some(&id), t0));
            assert_eq!((&read["route"], &read["body"]), (&json!(route), &shown));
            let mut sent = Value::Null;
            approvals.approve(&id, Scope::Page, t0, |to, held, _| {
                assert_eq!(to, route);
                sent = held.clone();
                Reply::json(200, &json!({}))
            });
            assert_eq!(sent, asked, "{route}");
            if route == "link/venue/link" {
                let stakes = &read["stakes"];
                assert_eq!(
                    (&stakes["verb"], &stakes["sentence"], &stakes["details"]),
                    (
                        &json!("Link account"),
                        &json!("Link an Acme paper account"),
                        &json!([
                            { "label": "Brokerage", "value": "Acme", "warn": false },
                            { "label": "Account type", "value": "Paper", "warn": false }
                        ])
                    )
                );
            }
        }
    }

    /// Asked for again, an order is told what became of its approval, before its preview and as it
    /// would park: under its `intent_id`, and a staged draft's `rev` under any until a no, its time
    /// or a refusal ends that ask. One that may have gone out is said as it was answered. Its
    /// `intent_id` with other terms or on another account is taken. None of these parks another, nor
    /// takes what the agent read. A plan's arm is one ask while the plan stands as it was.
    #[test]
    fn an_order_asked_for_again_is_its_one_approval() {
        const HOME: &str = "trading/taji_sim/draft/place";
        const ELSEWHERE: &str = "trading/taji_sim_2/draft/place";
        let t0 = 1_800_000_000;
        let id = Uuid::from_u128;
        for staged in [true, false] {
            let asks = |terms: u128, intent: u128| match staged {
                true => json!({ "rev": id(terms), "intent_id": id(intent) }),
                false => json!({ "draft": { "qty": terms.to_string() }, "intent_id": id(intent) }),
            };
            for became in [
                "waiting",
                "being sent",
                "sent",
                "maybe sent",
                "refused",
                "declined",
                "expired",
            ] {
                let approvals = Approvals::new(Stamper::booted());
                let taken = std::cell::Cell::new(0);
                let read = || {
                    taken.set(taken.get() + 1);
                    Vec::new()
                };
                let parking = |route: &str, body: Value| Parked {
                    route: route.into(),
                    ask: Ask::of(&body),
                    body,
                    origin: &read,
                    ..parked()
                };
                let first = body(&approvals.park(parking(HOME, asks(1, 2)), false, t0));
                let held = first["approval"].as_str().expect("an id").to_string();
                let state = |why: &str| {
                    let reason =
                        format!("approval {held} {why}; send a new intent_id to ask again");
                    (409, json!({ "error": "state", "reason": reason }))
                };
                let stands = match became {
                    "waiting" => (202, first.clone()),
                    "being sent" => {
                        let reason =
                            format!("approval {held} is being sent; ask again once it answers");
                        (409, json!({ "error": "in_flight", "reason": reason }))
                    }
                    "sent" => {
                        let node = format!("trading/taji_sim/orders/{}", id(2));
                        (200, json!({ "node": node, "intent_id": id(2) }))
                    }
                    "maybe sent" => (500, json!({ "intent_id": id(2) })),
                    "refused" => state("was refused"),
                    "declined" => state("was declined"),
                    _ => state("expired"),
                };
                let reason = format!(
                    "that intent_id is approval {held}'s, of other terms or on another account"
                );
                let reused = (
                    422,
                    json!({ "error": "intent_id_reused", "reason": reason }),
                );
                // Asked for by a draft still there, a sent order is one its venue refused.
                let ended = ["sent", "refused", "declined", "expired"].contains(&became);
                let by_rev = (staged && !ended).then_some(&stands);
                let again = |now: i64| {
                    for (what, route, asked, want) in [
                        ("the same", HOME, asks(1, 2), Some(&stands)),
                        ("another id", HOME, asks(1, 3), by_rev),
                        ("other terms", HOME, asks(4, 2), Some(&reused)),
                        ("another account", ELSEWHERE, asks(1, 2), Some(&reused)),
                        ("another order", ELSEWHERE, asks(1, 3), None),
                    ] {
                        let case = format!("{became}, staged {staged}: {what}");
                        let said = |reply: &Reply| (reply.status, body(reply));
                        let ask = Ask::of(&asked).expect("an ask");
                        let answered = approvals.again(route, &ask, false, now);
                        assert_eq!(answered.as_ref().map(said).as_ref(), want, "{case}");
                        let sent = approvals.sent(route, &ask, now);
                        let theirs = became == "sent" && route == HOME && what != "other terms";
                        assert_eq!(
                            sent.map(|(order, _)| order),
                            theirs.then_some(id(2)),
                            "{case}, once its draft is gone"
                        );
                        if let Some(want) = want {
                            let parks = approvals.park(parking(route, asked), false, now);
                            assert_eq!(&said(&parks), want, "{case}, as it parks");
                        }
                    }
                };
                let sends = |status: u16| {
                    approvals.approve(&held, Scope::Page, t0, |_, _, _| {
                        if became == "being sent" {
                            again(t0);
                        }
                        Reply::json(status, &json!({ "intent_id": id(2) }))
                    });
                };
                match became {
                    "being sent" => sends(202),
                    "sent" => {
                        sends(202);
                        again(t0);
                    }
                    "maybe sent" => {
                        sends(500);
                        again(t0);
                    }
                    "refused" => {
                        sends(409);
                        again(t0);
                    }
                    "declined" => {
                        approvals.decline(&held, Scope::Page, t0);
                        again(t0);
                    }
                    "expired" => again(t0 + APPROVAL_LIFE),
                    _ => again(t0),
                }
                let listed = body(&approvals.read(None, t0));
                assert_eq!(
                    (listed.as_array().map(Vec::len), taken.get()),
                    (Some(1), 1),
                    "{became}, staged {staged}: one approval, what was read taken once"
                );
            }
        }

        let approvals = Approvals::new(Stamper::booted());
        let arms = |plan_rev: u64| {
            let arm = json!({ "symbol": "equity:AAPL", "rev": id(1), "plan_rev": plan_rev });
            let parks = Parked {
                route: "trading/taji_sim/plans/arm".into(),
                ask: Ask::of(&arm),
                body: arm,
                ..parked()
            };
            body(&approvals.park(parks, false, t0))["approval"].clone()
        };
        let first = arms(1);
        assert_eq!(arms(1), first, "the plan as it was");
        assert_ne!(arms(2), first, "the plan revised");
        let held = first.as_str().expect("an id");
        approvals.approve(held, Scope::Page, t0, |_, _, _| {
            Reply::refusal(Code::NoAnswer, "the work answered nothing")
        });
        assert_ne!(arms(1), first, "its answer lost: armed or not, it is over");

        // Its venue refused the first: asked for anew, the draft was sent.
        let asks = |n: u128| json!({ "rev": id(1), "intent_id": id(n) });
        let mut last = None;
        for n in [2, 3] {
            let parks = Parked {
                ask: Ask::of(&asks(n)),
                body: asks(n),
                ..parked()
            };
            let held = body(&approvals.park(parks, false, t0))["approval"].clone();
            approvals.approve(held.as_str().expect("an id"), Scope::Page, t0, |_, _, _| {
                Reply::json(202, &json!({ "intent_id": id(n) }))
            });
            let ask = Ask::of(&asks(4)).expect("an ask");
            last = approvals.sent(HOME, &ask, t0).map(|(order, _)| order);
        }
        assert_eq!(last, Some(id(3)), "the order that went last");
    }

    /// `editable` is what an edit would answer: an order waiting, declined, expired or refused goes
    /// to the ticket, and one sent, being sent, walking its price or no order at all does not.
    /// While it moves its approval is neither approved, declined, edited again, expired nor
    /// forgotten, and asked for again it answers as it stood. The seat refused, it stands as it was;
    /// taken, one waiting is declined and a second edit names that draft.
    #[test]
    fn an_order_moving_to_the_ticket_is_nowhere_else() {
        const HOME: &str = "trading/taji_sim/draft/place";
        let t0 = 1_800_000_000;
        let late = t0 + 3 * APPROVAL_LIFE;
        let (rev, staged) = (Uuid::from_u128(9), Uuid::from_u128(7));
        let price = |cents| rust_decimal::Decimal::new(cents, 2);
        let item = "equity:RKLB".parse().expect("an item");
        let buy = taji_brokerage::intent::Side::Buy;
        let order = Draft::human(item, price(1250), price(1260), buy);
        let mut walks = order.clone();
        walks.chase = Some(taji_brokerage::intent::Chase {
            every_secs: 5,
            step: price(1),
            cap: price(1250),
            then: taji_brokerage::intent::ChaseEnd::Hold,
        });
        let card = |order: &Draft| Some(OrderAt::Card(Box::new(order.clone())));
        let refused = |code: Code| Some(Reply::refusal(code, "nothing was sent"));
        let sent = Reply::json(202, &json!({ "intent_id": Uuid::from_u128(1) }));
        let said = |reply: &Reply| (reply.status, body(reply));
        for (what, held, answered, at, state, editable) in [
            ("waiting", card(&order), None, t0, "pending", true),
            (
                "staged",
                Some(OrderAt::Ticket(staged)),
                None,
                t0,
                "pending",
                true,
            ),
            ("declined", card(&order), None, t0, "declined", true),
            (
                "expired",
                card(&order),
                None,
                t0 + APPROVAL_LIFE,
                "expired",
                true,
            ),
            (
                "refused",
                card(&order),
                refused(Code::StaleDraft),
                t0,
                "done",
                true,
            ),
            (
                "going out",
                card(&order),
                refused(Code::InFlight),
                t0,
                "done",
                false,
            ),
            ("sent", card(&order), Some(sent), t0, "done", false),
            ("walks its price", card(&walks), None, t0, "pending", false),
            ("no order", None, None, t0, "pending", false),
        ] {
            let approvals = Approvals::new(Stamper::booted());
            let asked = json!({ "draft": { "qty": "1" }, "intent_id": Uuid::from_u128(2) });
            let ask = Ask::of(&asked);
            let parks = Parked {
                route: HOME.into(),
                body: asked,
                ask: ask.clone(),
                held,
                ..parked()
            };
            let first = body(&approvals.park(parks, false, t0));
            let id = first["approval"].as_str().expect("an id");
            let stays = || {
                let reply = approvals.edit(id, Scope::Page, at, |_, _, _| panic!("{what}: moved"));
                (reply.status, body(&reply)["state"].clone())
            };
            if what == "declined" {
                approvals.decline(id, Scope::Page, t0);
            }
            if let Some(answer) = answered {
                approvals.approve(id, Scope::Page, t0, |_, _, _| {
                    assert_eq!(stays(), (409, json!("approved")), "{what}: being sent");
                    answer
                });
            }
            let read = |now| said(&approvals.read(Some(id), now));
            let again = |now| {
                let ask = ask.as_ref().expect("an ask");
                approvals.again(HOME, ask, false, now).as_ref().map(said)
            };
            let (stood, repeat) = (read(at), again(at));
            assert_eq!(
                (&stood.1["state"], &stood.1["editable"]),
                (&json!(state), &json!(editable)),
                "{what}"
            );
            if !editable {
                let refusal = match state {
                    "done" => (409, json!("done")),
                    _ => (400, Value::Null),
                };
                assert_eq!(stays(), refusal, "{what}");
                continue;
            }

            let mut going = stood.clone();
            going.1["editable"] = json!(false);
            let moving = |route: &str, seating: &Value, by: Scope| {
                assert_eq!(
                    (route, by),
                    ("trading/taji_sim/draft/seat_built", Scope::Page)
                );
                match what {
                    "staged" => assert_eq!(seating, &json!({ "rev": staged })),
                    _ => assert_eq!(seating["order"]["price"], "12.50", "{seating}"),
                }
                let nothing = |_: &str, _: &Value, _: Scope| panic!("{what}: moved twice");
                let reason = format!("approval {id} is being moved to the ticket");
                let refusal = json!({ "error": "state", "reason": reason, "state": state });
                for (act, reply) in [
                    (
                        "approved",
                        approvals.approve(id, Scope::Page, late, nothing),
                    ),
                    ("declined", approvals.decline(id, Scope::Page, late)),
                    ("edited", approvals.edit(id, Scope::Page, late, nothing)),
                ] {
                    assert_eq!(said(&reply), (409, refusal.clone()), "{what}: {act}");
                }
                assert_eq!(read(late), going, "{what}: neither expired nor forgotten");
                assert_eq!(again(late), repeat, "{what}: asked for again");
            };
            let full = Reply::refusal(Code::DraftOccupied, "full");
            for seats in [false, true] {
                let answer = approvals.edit(id, Scope::Page, at, |route, seating, by| {
                    moving(route, seating, by);
                    match seats {
                        true => Reply::json(200, &json!({ "node": "n", "rev": rev })),
                        false => full.clone(),
                    }
                });
                if !seats {
                    assert_eq!(said(&answer), said(&full), "{what}");
                    assert_eq!(read(at), stood, "{what}: a seat refused leaves it");
                    continue;
                }
                let left = match state {
                    "pending" => "declined",
                    ended => ended,
                };
                assert_eq!(
                    (answer.status, &body(&answer)["state"]),
                    (200, &json!(left)),
                    "{what}"
                );
                assert_eq!(read(at), said(&answer), "{what}");
            }
            let second = approvals.edit(id, Scope::Page, at, |_, seating, _| {
                assert_eq!(seating, &json!({ "rev": rev }), "{what}: in the ticket");
                full.clone()
            });
            assert_eq!(said(&second), said(&full), "{what}: edited again");
        }
    }

    /// An approval ends an hour after it parks, or sooner the end of the session its order is for:
    /// the first after it, by the class's own clock, a card of a closed market the next one's.
    #[test]
    fn an_approval_ends_with_the_session_it_names() {
        let equity = |symbol: &str| json!({ "Equity": { "symbol": symbol } });
        let option = |symbol: &str| json!(Instrument::of_symbol(symbol).expect("a symbol"));
        let of = |on: &Value, entry: Value, session: &str, tif: &str| {
            Some(order(json!({ "Order": {
                "instrument": on, "side": "Buy", "qty": "1", "entry": entry, "tif": tif,
                "session": session } })))
        };
        let limit = |on: &Value, session: &str| of(on, json!({ "Limit": "5" }), session, "Day");
        let spread = |near: &str, far: &str| {
            Some(order(json!({ "Spread": {
                "legs": [
                    { "instrument": format!("option:{near}"), "side": "Sell", "ratio": 1 },
                    { "instrument": format!("option:{far}"), "side": "Buy", "ratio": 1 },
                ],
                "qty": "1", "net": { "Credit": "1.25" }, "tif": "Day" } })))
        };
        let rklb = &equity("RKLB");
        let single = &option("RKLB270115C00012500");
        let index = &option("SPXW270115C06000000");
        let es = &json!({ "Future": { "root": "ES", "year": 2027, "month": 3 } });
        let es_option = &json!({ "FutureOption": { "contract": "ESH27 C6000" } });
        let btc = &json!({ "Crypto": { "pair": "BTC/USD" } });
        let euro = &json!({ "Forex": { "pair": "EUR/USD" } });
        let (hour, regular, extended, pre, all_day, open, close, futures) = (
            "An hour passed",
            "Regular hours ended",
            "Extended hours ended",
            "Pre-market ended",
            "The 24-hour session ended",
            "The open passed",
            "The close passed",
            "The futures session ended",
        );
        // New York time: Wednesday the 16th an ordinary day, Thursday the 24th a half
        // day, Friday the 25th closed.
        let rows = [
            (
                "noon",
                limit(rklb, "regular"),
                "2026-12-16T12:00",
                "2026-12-16T13:00",
                hour,
            ),
            (
                "regular",
                limit(rklb, "regular"),
                "2026-12-16T15:40",
                "2026-12-16T16:00",
                regular,
            ),
            (
                "a market order",
                of(rklb, json!("Market"), "regular", "Day"),
                "2026-12-16T15:40",
                "2026-12-16T16:00",
                regular,
            ),
            (
                "at the close itself",
                limit(rklb, "regular"),
                "2026-12-16T16:00",
                "2026-12-16T17:00",
                hour,
            ),
            (
                "a half day",
                limit(rklb, "regular"),
                "2026-12-24T12:50",
                "2026-12-24T13:00",
                regular,
            ),
            (
                "an option",
                limit(single, "regular"),
                "2026-12-16T15:40",
                "2026-12-16T16:00",
                regular,
            ),
            (
                "a 16:15 option",
                limit(index, "regular"),
                "2026-12-16T15:40",
                "2026-12-16T16:15",
                regular,
            ),
            (
                "a 16:15 option's half day",
                limit(index, "regular"),
                "2026-12-24T12:50",
                "2026-12-24T13:15",
                regular,
            ),
            (
                "a spread, by its first leg to close",
                spread("SPXW270115C06000000", "RKLB270115C00012500"),
                "2026-12-16T15:40",
                "2026-12-16T16:00",
                regular,
            ),
            (
                "extended",
                limit(rklb, "extended"),
                "2026-12-16T19:40",
                "2026-12-16T20:00",
                extended,
            ),
            (
                "extended, past the close",
                limit(rklb, "extended"),
                "2026-12-16T15:40",
                "2026-12-16T16:40",
                hour,
            ),
            (
                "extended, a half day",
                limit(rklb, "extended"),
                "2026-12-24T16:40",
                "2026-12-24T17:00",
                extended,
            ),
            (
                "an option's extended",
                limit(single, "extended"),
                "2026-12-16T15:40",
                "2026-12-16T16:15",
                extended,
            ),
            (
                "pre-market",
                limit(rklb, "pre"),
                "2026-12-16T09:10",
                "2026-12-16T09:30",
                pre,
            ),
            (
                "after hours",
                limit(rklb, "post"),
                "2026-12-16T19:40",
                "2026-12-16T20:00",
                extended,
            ),
            (
                "24 hours",
                limit(rklb, "24h"),
                "2026-12-16T19:40",
                "2026-12-16T20:00",
                all_day,
            ),
            (
                "24 hours, overnight",
                limit(rklb, "24h"),
                "2026-12-16T21:00",
                "2026-12-16T22:00",
                hour,
            ),
            (
                "a future",
                limit(es, "regular"),
                "2026-12-16T16:40",
                "2026-12-16T17:00",
                futures,
            ),
            (
                "a future option",
                limit(es_option, "regular"),
                "2026-12-16T16:40",
                "2026-12-16T17:00",
                futures,
            ),
            (
                "a Friday evening future",
                limit(es, "regular"),
                "2026-12-18T17:30",
                "2026-12-18T18:30",
                hour,
            ),
            (
                "a Friday future",
                limit(es, "regular"),
                "2026-12-18T16:40",
                "2026-12-18T17:00",
                futures,
            ),
            (
                "crypto",
                limit(btc, "regular"),
                "2026-12-16T15:40",
                "2026-12-16T16:40",
                hour,
            ),
            (
                "forex",
                limit(euro, "regular"),
                "2026-12-16T15:40",
                "2026-12-16T16:40",
                hour,
            ),
            (
                "GTC at a price",
                of(rklb, json!({ "Limit": "5" }), "regular", "Gtc"),
                "2026-12-16T15:40",
                "2026-12-16T16:40",
                hour,
            ),
            (
                "a GTC stop",
                of(rklb, json!({ "Stop": "5" }), "regular", "Gtc"),
                "2026-12-16T15:40",
                "2026-12-16T16:40",
                hour,
            ),
            (
                "a GTC future",
                of(es, json!({ "Limit": "5" }), "regular", "Gtc"),
                "2026-12-16T16:40",
                "2026-12-16T17:40",
                hour,
            ),
            (
                "a GTC trailing stop",
                of(
                    rklb,
                    json!({ "TrailingStop": { "Percent": "5" } }),
                    "regular",
                    "Gtc",
                ),
                "2026-12-16T15:55",
                "2026-12-16T16:55",
                hour,
            ),
            (
                "a trailing stop for the day",
                of(
                    rklb,
                    json!({ "TrailingStop": { "Percent": "5" } }),
                    "regular",
                    "Day",
                ),
                "2026-12-16T15:55",
                "2026-12-16T16:00",
                regular,
            ),
            (
                "a limit good till the week's end",
                of(rklb, json!({ "Limit": "5" }), "regular", "EndOfWeek"),
                "2026-12-16T15:55",
                "2026-12-16T16:55",
                hour,
            ),
            (
                "a limit good till a date",
                Some(order(json!({ "Order": {
                    "instrument": rklb, "side": "Buy", "qty": "1", "entry": { "Limit": "5" },
                    "session": "regular", "tif": { "Gtd": "2027-01-15" } } }))),
                "2026-12-16T15:55",
                "2026-12-16T16:55",
                hour,
            ),
            (
                "a GTC market order",
                of(rklb, json!("Market"), "regular", "Gtc"),
                "2026-12-16T15:40",
                "2026-12-16T16:00",
                regular,
            ),
            (
                "a GTC market order once SPY is under 600",
                Some(order(json!({ "Order": {
                    "instrument": rklb, "side": "Buy", "qty": "1", "entry": "Market",
                    "session": "regular", "tif": "Gtc", "constraints": { "activate": [
                        { "symbol": "SPY", "predicate": "Lte", "price": "600", "judge": "tick" }
                    ] } } }))),
                "2026-12-16T15:55",
                "2026-12-16T16:55",
                hour,
            ),
            (
                "a GTC volatility order",
                of(
                    single,
                    json!({ "Vol": { "volatility": "0.25", "per": "annual" } }),
                    "regular",
                    "Gtc",
                ),
                "2026-12-16T15:55",
                "2026-12-16T16:55",
                hour,
            ),
            (
                "at the open",
                of(rklb, json!("Moo"), "regular", "Day"),
                "2026-12-16T09:10",
                "2026-12-16T09:30",
                open,
            ),
            (
                "a limit at the open",
                of(rklb, json!({ "Loo": "5" }), "regular", "Day"),
                "2026-12-16T09:10",
                "2026-12-16T09:30",
                open,
            ),
            (
                "at the open, past it",
                of(rklb, json!("Moo"), "regular", "Day"),
                "2026-12-16T09:30",
                "2026-12-16T10:30",
                hour,
            ),
            (
                "at the close",
                of(rklb, json!("Moc"), "regular", "Day"),
                "2026-12-16T15:30",
                "2026-12-16T16:00",
                close,
            ),
            (
                "a limit at the close",
                of(rklb, json!({ "Loc": "5" }), "regular", "Day"),
                "2026-12-24T12:30",
                "2026-12-24T13:00",
                close,
            ),
            (
                "parked on a Saturday",
                limit(rklb, "regular"),
                "2026-12-19T12:00",
                "2026-12-19T13:00",
                hour,
            ),
            (
                "a Saturday market order",
                of(rklb, json!("Market"), "regular", "Day"),
                "2026-12-19T12:00",
                "2026-12-19T13:00",
                hour,
            ),
            (
                "no order",
                None,
                "2026-12-16T15:40",
                "2026-12-16T16:40",
                hour,
            ),
        ];
        let at = |et: &str| -> i64 {
            let et: jiff::civil::DateTime = et.parse().expect("a time");
            let et = et.in_tz("America/New_York").expect("New York");
            et.timestamp().as_second()
        };
        for (which, kind, shown, end, what) in rows {
            let ends = Ends::of(kind.as_ref(), at(shown));
            assert_eq!((ends.at, ends.what), (at(end), what), "{which}");
        }
    }

    /// Past its end a pending act is expired: approving or declining it is 409 `state`, naming
    /// `expired` and what ended, and sends nothing, a read shows it expired with that for its
    /// result, and an hour on it is forgotten.
    #[test]
    fn an_expired_approval_sends_nothing() {
        let limit = |session: &str| {
            Some(order(json!({ "Order": {
                "instrument": { "Equity": { "symbol": "AAPL" } }, "side": "Buy", "qty": "10",
                "entry": { "Limit": "185" }, "session": session, "tif": "Day" } })))
        };
        // Noon and 15:40 in New York.
        let (noon, late) = (1_797_440_400, 1_797_453_600);
        for (order, parked_at, end, ended) in [
            (None, noon, noon + APPROVAL_LIFE, "An hour passed"),
            (
                limit("regular"),
                noon,
                noon + APPROVAL_LIFE,
                "An hour passed",
            ),
            (limit("regular"), late, late + 1_200, "Regular hours ended"),
        ] {
            let approvals = Approvals::new(Stamper::booted());
            let parks = Parked { order, ..parked() };
            let parked = approvals.park(parks, false, parked_at);
            assert_eq!(parked.status, 202);
            let id = body(&parked)["approval"]
                .as_str()
                .expect("an id")
                .to_string();
            assert_eq!(body(&parked)["expires_at"], end, "{ended}");
            let listed = body(&approvals.read(None, end - 1));
            assert_eq!(
                (
                    &listed[0]["parked_at"],
                    &listed[0]["state"],
                    &listed[0]["result"]
                ),
                (&json!(parked_at), &json!("pending"), &Value::Null)
            );
            let why = format!("{ended} before this was approved; nothing was sent");
            assert_eq!(listed[0]["missed"], json!(why));
            let approve = approvals.approve(&id, Scope::Page, end, |_, _, _| {
                panic!("an expired approval sends nothing")
            });
            for refused in [approve, approvals.decline(&id, Scope::Page, end)] {
                assert_eq!(
                    (refused.status, body(&refused)),
                    (
                        409,
                        json!({
                            "error": "state",
                            "reason": format!("approval {id} is expired: {why}"),
                            "state": "expired",
                        })
                    )
                );
            }
            let read = body(&approvals.read(Some(&id), end));
            assert_eq!(
                (&read["state"], &read["result"], &read["missed"]),
                (
                    &json!("expired"),
                    &json!({ "status": 409, "body": { "error": "state", "reason": why } }),
                    &json!(why)
                )
            );
            assert_eq!(body(&approvals.read(None, end + APPROVAL_LIFE)), json!([]));
        }
    }

    /// A parked act is read with why it waits and the chat that parked it,
    /// `null` with none, and that chat is waiting on it only while it is
    /// pending.
    #[test]
    fn a_parked_act_is_read_with_its_why_and_its_chat_which_waits_on_it_while_pending() {
        let approvals = Approvals::new(Stamper::booted());
        let t0 = 1_800_000_000;
        let chat = ChatRef {
            session: "s1".into(),
            agent: "claude".into(),
            name: "Claude Code".into(),
        };
        let first = Parked {
            agent: Some(chat.clone()),
            ..parked()
        };
        let id = body(&approvals.park(first, false, t0))["approval"]
            .as_str()
            .expect("an id")
            .to_string();
        assert_eq!(approvals.park(parked(), true, t0).status, 202);
        let rows = body(&approvals.read(None, t0));
        assert_eq!(rows[1]["why"], "Approvals are on for this account.");
        assert_eq!(
            (&rows[0]["agent"], &rows[1]["agent"]),
            (&json!(chat), &Value::Null)
        );
        assert_eq!(
            approvals.parked_by("s1", t0).as_deref(),
            Some("draft/place on taji_sim")
        );
        assert_eq!(approvals.parked_by("s2", t0), None);
        approvals.decline(&id, Scope::Page, t0);
        assert_eq!(approvals.parked_by("s1", t0), None, "declined");

        let again = Parked {
            agent: Some(chat),
            ..parked()
        };
        approvals.park(again, false, t0);
        assert!(approvals.parked_by("s1", t0).is_some());
        assert_eq!(
            approvals.parked_by("s1", t0 + APPROVAL_LIFE),
            None,
            "expired"
        );
    }

    fn order(kind: Value) -> OrderKind {
        serde_json::from_value(kind).expect("an order kind")
    }

    /// A parked act on `taji_sim` placing `kind`, the draft `rev` names.
    fn placing(kind: &OrderKind, rev: Option<Uuid>) -> Parked<'static> {
        Parked {
            order: Some(kind.clone()),
            awaiting: awaiting(kind, rev),
            ..parked()
        }
    }

    fn rows(approvals: &Approvals, account: &str, now: i64) -> Value {
        body(&approvals.awaiting(account, now))["rows"].clone()
    }

    /// A pending place of one instrument is listed on its account with its
    /// price and exits, a draft's with its rev; a spread is not, another
    /// account lists none, and an approval approved, declined or expired
    /// leaves the list. The wire's `GET /read/trading/<acct>/awaiting` reads it.
    #[test]
    fn an_awaiting_order_is_listed_while_it_waits() {
        assert_eq!(awaited("/read/trading/taji_sim/awaiting"), Some("taji_sim"));
        assert_eq!(awaited("/read/trading/awaiting"), None);
        assert_eq!(awaited("/read/trading/a/b/awaiting"), None);

        let approvals = Approvals::new(Stamper::booted());
        let t0 = 1_800_000_000;
        let limit = order(json!({ "Order": {
            "instrument": { "Equity": { "symbol": "AAPL" } }, "side": "Buy", "qty": "10",
            "entry": { "Limit": "185" }, "exits": [{ "qty": "10", "take": "195", "stop": { "price": "182.10" } }],
            "tif": "Day" } }));
        let spread = order(json!({ "Spread": {
            "legs": [
                { "instrument": "option:SPY261016P00500000", "side": "Sell", "ratio": 1 },
                { "instrument": "option:SPY261016P00495000", "side": "Buy", "ratio": 1 },
            ],
            "qty": "1", "net": { "Credit": "1.25" }, "tif": "Day" } }));
        let rev = taji_types::ids::mint("draft");
        let id = |reply: Reply| {
            body(&reply)["approval"]
                .as_str()
                .expect("an id")
                .to_string()
        };
        let placed = id(approvals.park(placing(&limit, None), false, t0));
        approvals.park(placing(&spread, None), false, t0);
        let drafted = id(approvals.park(placing(&limit, Some(rev)), false, t0));
        assert_eq!(
            rows(&approvals, "taji_sim", t0),
            json!([
                { "approval": placed, "symbol": "equity:AAPL", "side": "buy", "qty": "10",
                  "order_type": "limit", "price": "185", "stops": ["182.10"], "takes": ["195"],
                  "draft_rev": null },
                { "approval": drafted, "symbol": "equity:AAPL", "side": "buy", "qty": "10",
                  "order_type": "limit", "price": "185", "stops": ["182.10"], "takes": ["195"],
                  "draft_rev": rev },
            ])
        );
        assert_eq!(rows(&approvals, "alpaca_paper_0000", t0), json!([]));

        approvals.decline(&placed, Scope::Page, t0);
        approvals.approve(&drafted, Scope::Page, t0, |_, _, _| {
            Reply::json(200, &json!({}))
        });
        assert_eq!(rows(&approvals, "taji_sim", t0), json!([]));
        approvals.park(placing(&limit, None), false, t0);
        assert_eq!(
            rows(&approvals, "taji_sim", t0).as_array().map(Vec::len),
            Some(1)
        );
        assert_eq!(
            rows(&approvals, "taji_sim", t0 + APPROVAL_LIFE),
            json!([]),
            "expired"
        );
    }
}
