//! The strategies' list, a strategy's arm form, its arm, halt, disarm
//! and resume (`GET /read/strategies`,
//! `GET /read/strategies/<desk>/<id>/<name>/arm`,
//! `POST /verb/strategies/<desk>/<id>/<name>/{arm,halt,disarm,resume}`),
//! and a plugin's live grant (`GET /read/plugins/<id>/live`, `POST
//! /verb/plugins/live`):
//! the paths parsed into the app's [`Asked`], the list's [`Row`] (which
//! `link.accounts[].strategies` lists too), and what the kernel answered
//! as the wire says it. Each act is `crate::strategies`'; this module
//! decides nothing but whether the token was the by-hand sheet's, whether
//! it was the agent's, and whether it is your approval of an arm or resume
//! your agent asked, which [`parked`] parks for you where the kernel
//! answered that only your approval lets it through.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use taji_plugin::Scope;
use taji_trading::strategy::{CancelOutcome, Holder, SourceConfig};

use super::approvals::{Approvals, Parked};
use super::code::Code;
use super::events::{StrategyHolder, StrategyPosition};
use super::{AppVerb, Reply, answers};
use crate::strategies::arm::{ArmOver, Armed, AskWhy, Asking, Refused, Sheet};
use crate::strategies::halt::{By, Stopped};
use crate::strategies::registry::{ArmBy, KernelWhy, Key, Side};
use crate::trading::stakes::{self, Stakes};

use crate::strategies::{ResumeOver, Resumed};

/// An arm ask, as the app answers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// The arm form of `<desk>/<id>/<name>`.
    Sheet {
        desk: String,
        id: String,
        name: String,
    },
    /// Its arm on `digest` by `by`; `over` what your approval was asked over.
    Arm {
        desk: String,
        id: String,
        name: String,
        digest: String,
        by: ArmBy,
        over: Option<ArmOver>,
    },
    /// Its halt by `by`, for `reason`.
    Halt {
        desk: String,
        id: String,
        name: String,
        by: By,
        reason: Option<String>,
    },
    /// Its disarm by `by`.
    Disarm {
        desk: String,
        id: String,
        name: String,
        by: By,
    },
    /// Its resume by `by`; `over` what your approval was asked over.
    Resume {
        desk: String,
        id: String,
        name: String,
        by: ArmBy,
        over: Option<ResumeOver>,
    },
    /// Plugin `id`'s live grant form.
    LiveForm { id: String },
    /// Plugin `id`'s live grant set (`on`) on `digest`, or cleared; `hand`
    /// where the by-hand sheet token posted it.
    Grant {
        id: String,
        on: bool,
        digest: Option<String>,
        hand: bool,
    },
}

/// The body of `plugins/live`.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "PluginLiveSet")]
pub struct Granting {
    /// The plugin's id.
    pub id: String,
    /// `true` opts it in, by hand in Taji's own window alone; `false` turns its opt-in off.
    pub on: bool,
    /// The `digest` of the live form you read; needed where `on` is `true`.
    #[serde(default)]
    pub digest: Option<String>,
}

/// What opting a plugin in to trade live would bind, as the kernel measured it.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "PluginLive")]
pub struct LiveRead {
    /// Its id.
    pub plugin: String,
    /// Its installed record's publisher.
    pub publisher: String,
    /// Its installed record's version.
    pub version: String,
    /// Its installed record's sha256: an update, or another publisher's package, ends the opt-in.
    pub sha256: String,
    /// Whether it is opted in now; `null` while Taji's vault is locked.
    pub live: Option<bool>,
    /// The kernel's words for the opt-in, in order.
    pub lines: Vec<String>,
    /// sha256 over `lines`, one per line: what a set posts.
    pub digest: String,
    /// What a set would meet now, in its order.
    pub refusals: Vec<FormRefusal>,
}

/// A plugin's live opt-in after a set or a clear.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "PluginLiveChanged")]
pub struct LiveSet {
    /// The plugin's id.
    pub id: String,
    /// Whether it is opted in now; `null` while Taji's vault is locked, its clear then held until the unlock.
    pub live: Option<bool>,
}

/// The body of an arm: the digest of the form you consented to.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "StrategyArm")]
pub struct Arming {
    /// The `digest` of the arm form you read.
    pub digest: String,
}

/// The body of a halt.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "StrategyHalt")]
pub struct Halting {
    /// Why, at most 40 bytes; "halted by you" or "halted by your agent" when absent.
    #[serde(default)]
    pub reason: Option<String>,
}

/// A row held by a halt, or ended by a disarm, and what its hold found and
/// did on its account.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StrategyStopped")]
pub struct StoppedRow {
    /// `seat:<desk>/<id>/<name>`.
    pub key: String,
    pub state: StoppedState,
    /// Who holds it: `person` or `agent`.
    pub holder: StrategyHolder,
    /// The reason its hold stands on: the first its holder gave.
    pub reason: String,
    /// Its own positions, which stay under its key.
    pub positions: Vec<StrategyPosition>,
    /// Its own orders still working once its entries were cancelled: an
    /// exit pair over its position, an entry whose fill its exits protect,
    /// one sent with no answer yet, or one whose cancel the venue did not
    /// confirm. The exits Taji holds for it are not among them, and still fire.
    pub working: Vec<String>,
    /// Each cancel the hold sent, with the venue's answer.
    pub cancelled: Vec<StoppedCancel>,
    /// Each of its orders the hold left working, and why.
    pub left: Vec<StoppedLeft>,
}

/// What a halt or a disarm left the row.
#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "StrategyStoppedState")]
pub enum StoppedState {
    /// Halted: held until you resume it.
    Held,
    /// Disarmed: out of Taji's index, its row and snapshot removed.
    Disarmed,
}

/// One cancel a hold sent.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StrategyCancel")]
pub struct StoppedCancel {
    /// The order's `intent_id`.
    pub intent: String,
    pub outcome: CancelWord,
    /// The venue's words, for `unresolved` and `refused`.
    pub reason: Option<String>,
}

/// A cancel's outcome.
#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "StrategyCancelOutcome")]
pub enum CancelWord {
    /// Cancelled at the venue.
    Canceled,
    /// It filled first.
    FilledInstead,
    /// Its entry had filled: the venue took the cancel of its exits.
    ExitsWithdrawn,
    /// Already ended.
    AlreadyTerminal,
    /// No answer within the wait: it may still work.
    Unresolved,
    /// The venue did not take the cancel: it works as before.
    Refused,
}

/// An order a hold left working.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StrategyLeft")]
pub struct StoppedLeft {
    /// The order's `intent_id`.
    pub intent: String,
    /// Why the hold did not cancel it.
    pub why: String,
}

/// What a resume lifted, and what still holds the row.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StrategyResumed")]
pub struct ResumedRow {
    /// `seat:<desk>/<id>/<name>`.
    pub key: String,
    pub state: ResumedState,
    /// The holds it lifted: `person`, `agent`.
    pub released: Vec<StrategyHolder>,
    /// The conditions it lifted: `crashed`, and `plugin_off` once its plugin is on.
    pub lifted: Vec<KernelWhy>,
    /// The conditions that still hold it, which only arming it again lifts.
    pub conditions: Vec<KernelWhy>,
    /// Its plugin's own hold, which only the plugin lifts.
    pub source: Option<String>,
}

/// A resumed row's state.
#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "StrategyResumedState")]
pub enum ResumedState {
    /// In force once the kernel puts it on the root.
    Armed,
    /// Still held: by `conditions`, or by `source`.
    Held,
}

/// A proposal's arm form, as the kernel measured it.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StrategyForm")]
pub struct Form {
    /// The kernel's own lines, in order.
    pub lines: Vec<FormLine>,
    /// The plugin's own words, drawn after the Arm button.
    pub says: String,
    /// sha256 over the lines and `says`: what an arm posts.
    pub digest: String,
    /// Whether it arms on the by-hand sheet token alone: its account is live or its approvals are on.
    pub by_hand: bool,
    /// What an arm would meet now, in its order: an account's existence and side, never what it holds.
    pub refusals: Vec<FormRefusal>,
}

/// One numbered line of an arm form.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StrategyFormLine")]
pub struct FormLine {
    /// Its number, 1 to 10; one number may hold several lines.
    pub n: u8,
    /// The kernel's words.
    pub text: String,
}

/// A reason an arm would be refused now.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StrategyFormRefusal")]
pub struct FormRefusal {
    /// The refusal's code.
    pub error: String,
    /// What to change, in words.
    pub reason: String,
}

/// A row armed.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StrategyArmed")]
pub struct ArmedRow {
    /// `seat:<desk>/<id>/<name>`.
    pub key: String,
    pub state: ArmedState,
    /// The digest it was armed on.
    pub digest: String,
}

/// An armed row's state.
#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "StrategyArmedState")]
pub enum ArmedState {
    Armed,
}

/// Every strategy: each row armed, then each proposal awaiting an arm.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "Strategies")]
pub struct Listed {
    pub rows: Vec<Row>,
}

/// A strategy as `GET /read/strategies` and `link.accounts[].strategies`
/// list it: an armed row, or a proposal awaiting an arm. One key may have
/// both: its row, and the proposal that would arm it again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "Strategy")]
pub struct Row {
    /// `seat:<desk>/<id>/<name>`, the source its orders carry.
    pub key: String,
    /// The Desk it trades for: `<desk>` of its routes.
    pub desk: String,
    /// The plugin that proposed it: `<id>` of its routes.
    pub plugin: String,
    /// `<name>` of its routes.
    pub name: String,
    /// The account's handle, as `link.accounts` lists it.
    pub account: String,
    pub side: crate::strategies::registry::Side,
    pub runner: crate::strategies::registry::Runner,
    pub state: RowState,
    /// What holds it, by holder; none on a row `armed` or `proposed`.
    pub holds: RowHolds,
    /// Taji's conditions on it, which `holds.kernel` words the first of.
    pub conditions: Vec<KernelWhy>,
    /// Whether arming or resuming it takes the by-hand sheet token: its account is live or its approvals are on.
    pub by_hand: bool,
    pub caps: crate::strategies::lines::Caps,
    pub orders: crate::strategies::lines::Orders,
    /// What it sets aside of the account, dollars.
    pub capital_usd: rust_decimal::Decimal,
    /// When the gate stops its orders; `null` for no expiry.
    #[schemars(with = "Option<String>")]
    pub expires: Option<jiff::Timestamp>,
    /// The sha256 of the program armed, a `child` row's; `null` for a `process` row and a proposal, whose arm form names it.
    pub program_digest: Option<String>,
    /// When it was armed; `null` for a proposal.
    #[schemars(with = "Option<String>")]
    pub armed_at: Option<jiff::Timestamp>,
    /// Whether its plugin is opted in to trade live now; `null` while Taji's vault is locked.
    pub plugin_live: Option<bool>,
}

/// Where a strategy stands, as its lane and the gate would act on it now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(rename = "StrategyState")]
pub enum RowState {
    /// A proposal awaiting an arm: `GET …/arm` is its form.
    Proposed,
    /// In force: its orders reach the gate.
    Armed,
    /// Out of force or held: `holds` says by whom and why.
    Held,
    /// Past the expiry it was armed with: only arming it again lifts it.
    Expired,
}

/// Each holder's reason, `null` where it holds nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "StrategyHolds")]
pub struct RowHolds {
    /// Yours: a halt by you; `resume` lifts it.
    pub person: Option<String>,
    /// Your agent's: a halt by it; `resume` lifts it.
    pub agent: Option<String>,
    /// Its plugin's own, on its own row; only the plugin lifts it.
    pub source: Option<String>,
    /// Taji's: `conditions`' first, a disarm on its way out, or what keeps it out of the gate.
    pub kernel: Option<String>,
}

/// `strategies/<desk>/<id>/<name>/<verb>` as its three names and its verb.
fn named(node: &str) -> Option<(String, String, String, &str)> {
    match node.split('/').collect::<Vec<_>>()[..] {
        [
            "strategies",
            desk,
            id,
            name,
            verb @ ("arm" | "halt" | "disarm" | "resume"),
        ] if !desk.is_empty() && !id.is_empty() && !name.is_empty() => {
            Some((desk.into(), id.into(), name.into(), verb))
        }
        _ => None,
    }
}

/// `GET /read/<node>` as the list, the arm form or a plugin's live form it
/// reads, where it names one.
pub(super) fn read(node: &str) -> Option<AppVerb> {
    if node == "strategies" {
        return Some(AppVerb::Strategies);
    }
    if let ["plugins", id, "live"] = node.split('/').collect::<Vec<_>>()[..]
        && !id.is_empty()
    {
        return Some(AppVerb::Strategy(Asked::LiveForm { id: id.into() }));
    }
    match named(node)? {
        (desk, id, name, "arm") => Some(AppVerb::Strategy(Asked::Sheet { desk, id, name })),
        _ => None,
    }
}

/// The body of your agent's arm as your approval sends it (by hand on the
/// agent's scope, which no token holds): its digest and what it was asked
/// over. Never in the schema: no client's body is read so.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovedArm {
    digest: String,
    over: Option<ArmOver>,
}

/// The body of your agent's resume as your approval sends it: what it was
/// asked over.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovedResume {
    over: ResumeOver,
}

/// Whether `target` is a strategy's arm or resume: the asks of your
/// agent's that park for your approval ([`parked`]).
pub(super) fn asks(target: &str) -> bool {
    matches!(named(target), Some((.., "arm" | "resume")))
}

/// `POST /verb/<target>` as the act it asks, where it names one: the
/// by-hand sheet token's alone (a phone's inside its window among them)
/// arms, resumes and grants by hand, the agent's arms, resumes, halts and
/// disarms as the agent, and your approval of an arm or resume your agent
/// asked (the agent's scope by hand) arms or resumes as approved.
pub(super) fn verb(
    target: &str,
    body: &[u8],
    (scope, hand): (Scope, bool),
) -> Option<Result<AppVerb, Reply>> {
    let approved = hand && scope == Scope::Agent;
    let hand = hand && scope == Scope::Sheet;
    if target == "plugins/live" {
        let asked =
            answers::ask::<Granting>(body).map(|Granting { id, on, digest }| Asked::Grant {
                id,
                on,
                digest,
                hand,
            });
        return Some(asked.map(AppVerb::Strategy));
    }
    let (desk, id, name, verb) = named(target)?;
    let (by, arm_by) = match scope {
        Scope::Agent if approved => (By::Agent, ArmBy::Approved),
        Scope::Agent => (By::Agent, ArmBy::Agent),
        _ if hand => (By::Person, ArmBy::Hand),
        _ => (By::Person, ArmBy::Plain),
    };
    let asked = match verb {
        "arm" if approved => {
            answers::ask::<ApprovedArm>(body).map(|ApprovedArm { digest, over }| Asked::Arm {
                desk,
                id,
                name,
                digest,
                by: arm_by,
                over,
            })
        }
        "arm" => answers::ask::<Arming>(body).map(|Arming { digest }| Asked::Arm {
            desk,
            id,
            name,
            digest,
            by: arm_by,
            over: None,
        }),
        "halt" => answers::ask::<Halting>(body).map(|Halting { reason }| Asked::Halt {
            desk,
            id,
            name,
            by,
            reason,
        }),
        "disarm" => {
            answers::ask::<answers::Nothing>(body).map(|_| Asked::Disarm { desk, id, name, by })
        }
        _ if approved => {
            answers::ask::<ApprovedResume>(body).map(|ApprovedResume { over }| Asked::Resume {
                desk,
                id,
                name,
                by: arm_by,
                over: Some(over),
            })
        }
        _ => answers::ask::<answers::Nothing>(body).map(|_| Asked::Resume {
            desk,
            id,
            name,
            by: arm_by,
            over: None,
        }),
    };
    Some(asked.map(AppVerb::Strategy))
}

/// The arm form's answer.
#[must_use]
pub fn sheet(answered: Result<Sheet, Refused>) -> Reply {
    match answered {
        Ok(sheet) => Reply::of(200, &form(sheet)),
        Err(refused) => refusal(refused),
    }
}

fn form(
    Sheet {
        form,
        by_hand,
        refusals,
    }: Sheet,
) -> Form {
    Form {
        lines: (form.lines.into_iter())
            .map(|line| FormLine {
                n: line.n,
                text: line.text,
            })
            .collect(),
        says: form.says,
        digest: form.digest,
        by_hand,
        refusals: (refusals.into_iter())
            .map(|(error, reason)| FormRefusal { error, reason })
            .collect(),
    }
}

/// An arm form as your agent's parked arm previews it: the whole
/// `StrategyForm`.
#[must_use]
pub fn form_preview(sheet: Sheet) -> serde_json::Value {
    serde_json::to_value(form(sheet)).unwrap_or_default()
}

/// The content type of the kernel's answer to your agent's ask that only
/// your approval lets through ([`Refused::Asks`]): [`parked`] parks it, and
/// no client is answered it.
const ASKS: &str = "application/x-taji-asks+json";

/// [`Asking`] as the kernel answers it to the wire.
#[derive(Serialize, Deserialize)]
struct Ask {
    key: String,
    account: String,
    act: String,
    why: String,
    preview: serde_json::Value,
    body: serde_json::Value,
    stakes: Stakes,
}

/// What a strategy's arm (`arm`) or resume puts at stake: it places orders on
/// its own on `side`'s account, each up to its cap, and the rows its gate sets.
pub(crate) fn stakes(arm: bool, key: &Key, side: Side, gate: &SourceConfig) -> Stakes {
    let mut rows = vec![
        stakes::strategy_row("Strategy", format!("{} · {}", key.plugin(), key.name())),
        stakes::strategy_row(
            "Cap",
            format!(
                "{} at a time",
                crate::trading::ticket::usd(gate.notional_cap)
            ),
        ),
        stakes::strategy_row("Orders a minute", gate.max_intents_per_minute.to_string()),
    ];
    if let Some(expires) = gate.expires {
        rows.push(stakes::strategy_row(
            "Expires",
            expires.strftime("%Y-%m-%d %H:%M UTC").to_string(),
        ));
    }
    stakes::of_strategy(arm, key.name(), side, Some(gate.notional_cap), rows)
}

fn asking(asking: Asking) -> Reply {
    let Asking {
        key,
        account,
        why,
        preview,
        body,
        stakes,
    } = asking;
    let verb = if body.get("digest").is_some() {
        "arm"
    } else {
        "resume"
    };
    let why = match why {
        AskWhy::Live => "Arming or resuming a strategy on a live account is yours to approve.",
        AskWhy::Approvals => "Approvals are on for this account.",
        AskWhy::Yours => "You held this strategy: letting it trade again is yours to approve.",
    };
    let asked = Ask {
        act: format!("{verb} {}", key.source()),
        key: key.source(),
        account,
        why: why.into(),
        preview,
        body,
        stakes,
    };
    Reply {
        content_type: ASKS,
        ..Reply::of(202, &asked)
    }
}

/// `reply` to an in-process ask on the agent's scope that no connection
/// parks (the Agent panel's own kernel reads): an [`ASKS`] answer is refused
/// 403 `hand`, so it never reaches a client and nothing parks.
pub(super) fn unasked(reply: Reply) -> Reply {
    if reply.content_type == ASKS {
        return Reply::refusal(
            Code::Hand,
            "your agent asks to arm or resume a strategy on its own token alone",
        );
    }
    reply
}

/// Your agent's arm or resume on `target` as the kernel answered it:
/// parked for your approval where only that lets it through (202
/// `Awaiting`; 409 `busy` while an ask of its key waits; 429
/// `approvals_full`), else the answer as it stands.
pub(super) fn parked(
    reply: Reply,
    target: &str,
    approvals: &Approvals,
    window: bool,
    (agent, client): (
        Option<crate::agent::ChatRef>,
        Option<super::events::ClientRef>,
    ),
    now: i64,
) -> Reply {
    if reply.content_type != ASKS {
        return reply;
    }
    let Ok(asked) = serde_json::from_slice::<Ask>(&reply.body) else {
        return Reply::refusal(Code::NoAnswer, "the kernel's ask would not read");
    };
    let parked = Parked {
        route: target.into(),
        body: asked.body,
        sent: None,
        summary: format!("{} on {}", asked.act, asked.account),
        account: Some(asked.account),
        act: asked.act,
        preview: asked.preview,
        stakes: asked.stakes,
        agent,
        client,
        pane: None,
        item: None,
        why: asked.why,
        origin: &Vec::new,
        scope: Scope::Agent,
        key: Some(asked.key),
        order: None,
        awaiting: None,
        ask: None,
        held: None,
    };
    approvals.park(parked, window, now)
}

/// The arm's answer.
#[must_use]
pub fn armed(answered: Result<Armed, Refused>) -> Reply {
    match answered {
        Ok(Armed { key, digest }) => Reply::of(
            200,
            &ArmedRow {
                key,
                state: ArmedState::Armed,
                digest,
            },
        ),
        Err(refused) => refusal(refused),
    }
}

/// A halt's answer.
#[must_use]
pub fn halted(answered: Result<Stopped, Refused>) -> Reply {
    stopped(answered, StoppedState::Held)
}

/// A disarm's answer.
#[must_use]
pub fn disarmed(answered: Result<Stopped, Refused>) -> Reply {
    stopped(answered, StoppedState::Disarmed)
}

fn stopped(answered: Result<Stopped, Refused>, state: StoppedState) -> Reply {
    let Stopped {
        key,
        by,
        reason,
        held,
        told: _,
    } = match answered {
        Ok(stopped) => stopped,
        Err(refused) => return refusal(refused),
    };
    let word = |outcome: &CancelOutcome| match outcome {
        CancelOutcome::Canceled => (CancelWord::Canceled, None),
        CancelOutcome::FilledInstead => (CancelWord::FilledInstead, None),
        CancelOutcome::ExitsWithdrawn => (CancelWord::ExitsWithdrawn, None),
        CancelOutcome::AlreadyTerminal(_) => (CancelWord::AlreadyTerminal, None),
        CancelOutcome::Unresolved { reason } => (CancelWord::Unresolved, Some(reason.clone())),
        CancelOutcome::Refused { reason } => (CancelWord::Refused, Some(reason.clone())),
    };
    let ended = |id: &uuid::Uuid| {
        (held.cancelled.iter()).any(|(c, outcome)| {
            c == id
                && matches!(
                    word(outcome).0,
                    CancelWord::Canceled
                        | CancelWord::FilledInstead
                        | CancelWord::ExitsWithdrawn
                        | CancelWord::AlreadyTerminal
                )
        })
    };
    Reply::of(
        200,
        &StoppedRow {
            key,
            state,
            holder: by.holder(),
            reason,
            positions: (held.positions.iter())
                .map(|(_, p)| StrategyPosition {
                    symbol: p.instrument.id(),
                    qty: p.qty.to_string(),
                })
                .collect(),
            working: (held.working.iter())
                .filter(|id| !ended(id))
                .map(ToString::to_string)
                .collect(),
            cancelled: (held.cancelled.iter())
                .map(|(id, outcome)| {
                    let (outcome, reason) = word(outcome);
                    StoppedCancel {
                        intent: id.to_string(),
                        outcome,
                        reason,
                    }
                })
                .collect(),
            left: (held.left.iter())
                .map(|(id, why)| StoppedLeft {
                    intent: id.to_string(),
                    why: why.clone(),
                })
                .collect(),
        },
    )
}

/// A resume's answer.
#[must_use]
pub fn resumed(answered: Result<Resumed, Refused>) -> Reply {
    let resumed = match answered {
        Ok(resumed) => resumed,
        Err(refused) => return refusal(refused),
    };
    let state = if resumed.conditions.is_empty() && resumed.source.is_none() {
        ResumedState::Armed
    } else {
        ResumedState::Held
    };
    Reply::of(
        200,
        &ResumedRow {
            key: resumed.key,
            state,
            released: (resumed.released.into_iter())
                .filter_map(|holder| match holder {
                    Holder::Person => Some(StrategyHolder::Person),
                    Holder::Agent => Some(StrategyHolder::Agent),
                    Holder::Source | Holder::Kernel => None,
                })
                .collect(),
            lifted: resumed.lifted,
            conditions: resumed.conditions,
            source: resumed.source,
        },
    )
}

/// A plugin's live form's answer.
#[must_use]
pub fn live_form(answered: Result<crate::strategies::live::Form, Refused>) -> Reply {
    match answered {
        Ok(form) => Reply::of(
            200,
            &LiveRead {
                plugin: form.plugin,
                publisher: form.publisher,
                version: form.version,
                sha256: form.sha256,
                live: form.live,
                lines: form.lines,
                digest: form.digest,
                refusals: (form.refusals.into_iter())
                    .map(|(error, reason)| FormRefusal { error, reason })
                    .collect(),
            },
        ),
        Err(refused) => refusal(refused),
    }
}

/// A live grant's set or clear's answer.
#[must_use]
pub fn granted(answered: Result<crate::strategies::live::Granted, Refused>) -> Reply {
    match answered {
        Ok(granted) => Reply::of(
            200,
            &LiveSet {
                id: granted.id,
                live: granted.live,
            },
        ),
        Err(refused) => refusal(refused),
    }
}

fn refusal(refused: Refused) -> Reply {
    use crate::strategies::registry::Refused as Registry;
    match refused {
        Refused::BadAsk(why) => Reply::refusal(Code::BadAsk, why),
        Refused::NotFound(why) => Reply::refusal(Code::NotFound, why),
        Refused::Hand(why) => Reply::refusal(Code::Hand, why),
        Refused::Proposal(why) => Reply::refusal(Code::Proposal, why),
        Refused::Desk(why) => Reply::refusal(Code::Desk, why),
        Refused::Account(why) => Reply::refusal(Code::Account, why),
        Refused::Consent(form) => Reply::refusal_with(
            Code::Consent,
            "the form changed since you read it: read it again",
            json!({"lines": form.lines, "says": form.says, "digest": form.digest}),
        ),
        Refused::NotRunning(why) => Reply::refusal(Code::NotRunning, why),
        Refused::Parked(why) => Reply::refusal(Code::Parked, why),
        Refused::Journal(why) => Reply::refusal(Code::Journal, why),
        Refused::Bounds(why) => Reply::refusal(Code::Bounds, why),
        Refused::Unarmable(all) => {
            let reason = (all.iter())
                .map(|(error, reason)| format!("{error}: {reason}"))
                .collect::<Vec<_>>()
                .join("; ");
            let refusals: Vec<_> = (all.into_iter())
                .map(|(error, reason)| FormRefusal { error, reason })
                .collect();
            Reply::refusal_with(Code::Refused, reason, json!({ "refusals": refusals }))
        }
        Refused::LiveClosed(why) => Reply::refusal(Code::LiveClosed, why),
        Refused::LiveGrant(why) => Reply::refusal(Code::LiveGrant, why),
        Refused::NotInstalled(why) => Reply::refusal(Code::NotInstalled, why),
        Refused::Changed(why) => Reply::refusal(Code::Consent, why),
        Refused::Asks(asked) => asking(*asked),
        Refused::LiveConsent { lines, digest } => Reply::refusal_with(
            Code::Consent,
            "the plugin changed since you read its live form: read it again",
            json!({"lines": lines, "digest": digest}),
        ),
        Refused::Registry(e) => {
            let code = match &e {
                Registry::BadAsk => Code::BadAsk,
                Registry::Unsealed => Code::Unsealed,
                Registry::Locked => Code::Locked,
                Registry::Full => Code::Full,
                Registry::Proposal => Code::Proposal,
                Registry::Consent => Code::Consent,
                Registry::Hand | Registry::Halted(_) => Code::Hand,
                Registry::Index | Registry::Vault(_) => Code::Vault,
                Registry::Disk(_) => Code::Io,
            };
            Reply::refusal(code, registered(&e))
        }
    }
}

/// The registry's refusal in a person's words.
fn registered(e: &crate::strategies::registry::Refused) -> String {
    use crate::strategies::registry::Refused as Registry;
    match e {
        Registry::Unsealed => "Taji's vault is not set up: seal it first".into(),
        Registry::Locked => "Taji's vault is locked: unlock it first".into(),
        Registry::Full => format!(
            "Taji holds {} strategies: disarm one first",
            crate::strategies::registry::MAX_ROWS
        ),
        Registry::Proposal => "it has no proposal".into(),
        Registry::Consent => "the form changed since you read it: read it again".into(),
        Registry::BadAsk => "no strategy's key".into(),
        Registry::Hand => {
            "it is held approvals_on or live_grant: arm it again by hand in Taji's own window"
                .into()
        }
        Registry::Halted(reason) => format!(
            "you held it ({reason}) before your agent disarmed it: arm it yourself in Taji's own window"
        ),
        Registry::Index | Registry::Vault(_) => "Taji's vault would not sign it".into(),
        Registry::Disk(e) => format!("its files: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use serde_json::Value;

    /// Your agent's arm of a live row parks with its stakes: it keeps acting
    /// on its own with real money, up to its cap, and names its gate's rows.
    #[test]
    fn an_arm_parks_standing_with_its_cap() {
        let key = Key::new("d1", "momo", "breakout").expect("a key");
        let gate = SourceConfig {
            kill: false,
            expires: Some("2026-12-31T21:00:00Z".parse().expect("an instant")),
            max_intents_per_minute: 6,
            notional_cap: Decimal::new(1_000, 0),
            allow: Vec::new(),
            position_limits: Default::default(),
            capped_only: false,
            hours: None,
            max_contracts: Decimal::ONE,
            max_future_contracts: Decimal::ONE,
            max_ref_price_age_ms: 5_000,
        };
        let reply = asking(Asking {
            stakes: stakes(true, &key, Side::Live, &gate),
            key,
            account: "alpaca_live_0000".into(),
            why: AskWhy::Live,
            preview: Value::Null,
            body: json!({ "digest": "d" }),
        });
        let approvals = Approvals::new(super::super::ws::Stamper::booted());
        let target = "strategies/d1/momo/breakout/arm";
        assert_eq!(
            parked(reply, target, &approvals, false, (None, None), 0).status,
            202
        );
        let read: Value = serde_json::from_slice(&approvals.read(None, 0).body).expect("json");
        let stakes = &read[0]["stakes"];
        assert_eq!(
            (
                &stakes["verb"],
                &stakes["sentence"],
                &stakes["side"],
                &stakes["standing"],
                &stakes["notional"],
                &stakes["buying_power_pct"]
            ),
            (
                &json!("Arm strategy"),
                &json!(
                    "Let breakout place orders on its own with real money · up to $1,000.00 at a time"
                ),
                &json!("live"),
                &json!(true),
                &json!("1000"),
                &Value::Null
            ),
            "{stakes}"
        );
        assert_eq!(
            stakes["details"],
            json!([
                { "label": "Strategy", "value": "momo · breakout", "warn": false },
                { "label": "Cap", "value": "$1,000.00 at a time", "warn": false },
                { "label": "Orders a minute", "value": "6", "warn": false },
                { "label": "Expires", "value": "2026-12-31 21:00 UTC", "warn": false }
            ])
        );
    }
}
