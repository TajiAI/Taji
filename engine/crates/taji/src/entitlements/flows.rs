//! Every served link form as a guided flow (`GET /read/flows`): the
//! manifest's `do` steps after the kernel's `vault`, then its `type` or
//! `sign_in`, whether it is `done`, and where it stands (`at`). Nothing is
//! stored: each read derives it from the facts `forms::seat` seats the
//! form on (a channel's row, a voice provider's row, the remote-access arm's node, a venue's sealed
//! record, a data provider's entry), the vault's state, the link in flight and
//! a channel's kept failure.

use std::collections::BTreeMap;

use super::link::Classes;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;
use taji_plugin::{FieldKind, LinkKind};
use taji_types::Venue;

use super::forms::Form;
use crate::agent::{Hand, HandState};
use crate::wire::channels::KeptFailure;

/// A channel's `(in-flight step, kept failure)`, `None` for an id no arm has.
pub type ChannelStanding = Option<(Option<String>, Option<KeptFailure>)>;

/// The remote-access arm as its form's flow reads it: `GET /read/remote`'s body, the step the arm last said, and
/// whether a phone paired on the live code (with none minted, whether any phone is paired).
pub struct RemoteStanding {
    pub node: Value,
    pub said: Option<String>,
    pub paired: bool,
}

/// What a flow is derived from: `GET /read/link`'s body, `GET /read/channels`'
/// rows, `GET /read/voice`'s body, a channel's `(in-flight step, kept failure)` by id, the remote-access arm's standing (`None` with no arm), a flow's
/// carried field names, a flow's mark `(step, at_utc)`, what a plugin's plan grants per class
/// (`None` where it serves no bars), a flow's handed-off chat's hand
/// ([`crate::agent::Agent::handed`]) and whether `flow/need` is set, `GET /read/agent`'s body, and whether this binary
/// must move to Applications before it can connect an agent.
pub struct Facts<'a> {
    pub link: &'a Value,
    pub channels: &'a Value,
    pub voice: &'a Value,
    pub standing: &'a dyn Fn(&str) -> ChannelStanding,
    pub remote: Option<&'a RemoteStanding>,
    pub carried: &'a dyn Fn(&str) -> Vec<String>,
    pub mark: &'a dyn Fn(&str) -> Option<(String, i64)>,
    pub can: &'a dyn Fn(&str) -> Option<Classes>,
    pub hand: &'a dyn Fn(&str) -> Option<(Hand, bool)>,
    pub agent: &'a Value,
    pub moves: bool,
}

/// Every flow by its id: each served form's, then the kernel's own `vault`, `agent` and `first`.
#[derive(Serialize, JsonSchema)]
pub struct Flows(pub BTreeMap<String, Flow>);

/// A link form stepped through, or one of the kernel's own.
#[derive(Serialize, JsonSchema)]
pub struct Flow {
    /// The form's title.
    pub title: String,
    /// The plugin the form links, `null` on the kernel's own.
    pub plugin: Option<String>,
    /// The form's id, as `link/forms` serves it.
    pub form: String,
    /// The field names carried in memory for the flow (`flow/secret`), `[]` when none.
    pub carried: Vec<String>,
    /// The chat `flow/hand` started for the flow while it is open on the running agent and the flow
    /// is not `done`, else `null` (a read that finds the flow `done` ends the hand-off). A `working`
    /// turn is `needs_you` while `flow/need` is set or the standing step (`at.step`, else the first
    /// step not `done`) is `yours`, and an ended turn is `needs_you`, `why` that step's `title`.
    pub hand: Option<Hand>,
    /// The panel the form opens on, off its manifest.
    pub brief: Brief,
    /// The short ask the sheet hands to the Agent panel (naming the title, id and MCP tools), `null`
    /// when `done` or `carried` is not empty: the agent does the steps it can and walks the user
    /// through their `yours` ones.
    pub prompt: Option<String>,
    /// The kernel's `vault` (the form seals a secret and the vault is not `unlocked`), then the
    /// manifest's `do` steps, then `type` (it has fields), `pair` (its manifest sets `pairs = true`)
    /// and `sign_in` (it is OAuth, or its sign-in opens a host). On the remote-access arm's form, the
    /// step its link stands on while `linking` opens `GET /read/remote`'s `open`, "Sign in" on the
    /// first step (the arm's sign-in).
    pub steps: Vec<Step>,
    /// Whether it is linked: a channel's or a voice provider's row `linked` or `locked`, the remote-access arm `on` or
    /// `off` with a phone paired, a venue's record sealed in the form's env, a data provider's
    /// `link.data` entry.
    pub done: bool,
    /// On a done flow whose plugin serves bars, what its plan grants per class (the hub's
    /// `grants.json`, as `link.data` reads it), else `null`.
    pub can: Option<Classes>,
    /// The form's manifest sentence for what the user does once it is linked, else `null`.
    pub after: Option<String>,
    /// The page `flow/open {flow, step: "after"}` opens for `after`, the manifest's `after_open`, else `null`.
    pub after_open: Option<Open>,
    /// Where the flow stands, the first that holds: its link in flight (the step its channel's arm
    /// last said, else `sign_in` once `link.linking` names its record and URL); `vault` while it is
    /// a step; `type` while `carried` is not empty; a channel's kept refusal word (on the step whose
    /// `fails` holds it, else the step last said, else the first); any other form's `link.last`
    /// where its `record` is the form's record (else its plugin), `ok` is false and `err` is not
    /// `cancelled`, none while the flow's mark is later than `last.at_utc` (on the step whose
    /// `fails` holds it, else where the vocabulary places it: `invalid_key`, `rejected`, `callback`
    /// on `type`; `timeout`, `exchange`, `register` on `sign_in`; `denied` on `sign_in` else
    /// `type`; `unreachable` and `storage_failed` on the last step); `pair` while the channel's row
    /// is `pairing`; a `sign_in` that lapsed (`due` on a done flow whose `link.venues.<plugin>.relink`
    /// is true, `expired` where `link.data.<plugin>.expired` is); on a flow not done the step after
    /// its mark; else
    /// `null`. The remote-access arm's form stands instead on the step the arm last said while
    /// `linking` (else the first); on a kept `error`, the step whose `fails` holds it with its
    /// `refusals` sentence, else the step last said (else the first) as the word `remote` with the
    /// error's sentence; on `pair` while `on` with no phone paired on the live code; else `null`. A
    /// step before `at` is `done`, and with none every step is as the flow.
    pub at: Option<Standing>,
}

/// A form's panel: why link it, its act, and the fields typed on its `type` step.
#[derive(Serialize, JsonSchema)]
pub struct Brief {
    /// Why link it, the manifest's `brief.why`.
    pub why: String,
    /// The act's words, whose press in the sheet seals the link.
    pub act: String,
    /// The fields typed on `type`, in the manifest's order; none asked aside on a step.
    pub fields: Vec<BriefField>,
}

/// A field typed on a form's `type` step.
#[derive(Serialize, JsonSchema)]
pub struct BriefField {
    /// The name its value is posted under.
    pub name: String,
    /// What the sheet calls it.
    pub label: String,
    /// Whether it is a secret: one an agent made goes to `flow/secret`.
    pub secret: bool,
}

/// One step of a flow.
#[derive(Serialize, JsonSchema)]
pub struct Step {
    /// The step's id, unique within its flow; `at.step` names one.
    pub id: String,
    #[serde(flatten)]
    pub kind: StepKind,
    /// The step's heading in the sheet.
    pub title: String,
    /// The sentence the sheet shows under the heading.
    pub say: String,
    /// The place `flow/open` opens for the step, else `null`.
    pub open: Option<Open>,
    /// The refusal words that land on the step.
    pub fails: Vec<String>,
    /// Whether the user's own hand is required: the manifest's on `do`; `true` on `vault`,
    /// `sign_in` and `pair`; `false` on `type`.
    pub yours: bool,
    /// Whether the flow is past it: a step before `at` is, and with no `at` every step is as the flow.
    pub done: bool,
}

/// A step's kind: the kernel's `vault`, a manifest's `do`, then `type`, `pair` and `sign_in`.
#[derive(Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StepKind {
    /// Sealing or unlocking the vault, the user's own.
    Vault,
    /// A step the form's manifest declares.
    Do {
        /// The form's `on` fields that name the step, `[]` when none: they are no `type`, no vault
        /// and not in `brief.fields`.
        fields: Vec<StepField>,
    },
    /// Typing the form's fields (`brief.fields`).
    Type,
    /// Sending the code Taji shows to the bot from the owner's own account, or pairing a phone by its QR.
    Pair,
    /// Signing in to the venue in the browser.
    SignIn,
}

/// A field a `do` step asks aside.
#[derive(Serialize, JsonSchema)]
pub struct StepField {
    /// The name its value is posted under.
    pub name: String,
    /// What the sheet calls it.
    pub label: String,
    /// The manifest's line under it, `null` for none.
    pub help: Option<String>,
}

/// A step's place to open, as the sheet's button.
#[derive(Serialize, JsonSchema)]
pub struct Open {
    /// An `https://` URL or one of the kernel's places (`taji_plugin::OPEN_TARGETS`).
    pub to: String,
    /// "Open System Settings", "Open Messages" or "Open <host>".
    pub label: String,
}

/// Where a flow stands.
#[derive(Serialize, JsonSchema)]
pub struct Standing {
    /// The step it stands on.
    pub step: String,
    /// The refusal word that put it there: a kept refusal's, `link.last.err`, a lapsed sign-in's `due`
    /// or `expired`, the agent flow's `move_first`; else `null`.
    pub word: Option<String>,
    /// The sentence for `word`: the form's `refusals` (`relink` for `due`), else the kernel's for the
    /// link vocabulary, else the word as written.
    pub say: Option<String>,
    /// `link.last.reason`, the vendor's own words, on a `link.last` refusal; else `null`.
    pub detail: Option<String>,
    /// The second it is worth trying again or looking: a `link.last` refusal's plus the form's
    /// `holds[err]`, a `due` sign-in's `refresh_by_utc`, a mark's `at_utc` plus the next step's
    /// `wait_s`; else `null`.
    pub until_utc: Option<i64>,
}

/// `GET /read/flows`'s body: every served form by its id, then the kernel's own `vault`, `agent` and `first`.
#[must_use]
pub fn read(registry: &crate::plugin::Registry, facts: &Facts) -> Flows {
    let forms = super::forms::forms(registry);
    let mut flows: BTreeMap<String, Flow> = (forms.iter())
        .map(|form| (form.decl.form.clone(), flow(form, facts)))
        .collect();
    flows.insert("vault".into(), vault(facts));
    flows.insert("agent".into(), agent(facts));
    flows.insert("first".into(), first(&forms, facts));
    Flows(flows)
}

/// A step not yet `done` of `kind`.
fn step(id: &str, kind: StepKind, title: &str, say: &str, open: Option<Open>, yours: bool) -> Step {
    Step {
        id: id.into(),
        kind,
        title: title.into(),
        say: say.into(),
        open,
        fails: Vec::new(),
        yours,
        done: false,
    }
}

/// An `at`: the step, and for a refusal its word, sentence and the vendor's words; `until` is the
/// epoch second it is worth trying again or looking.
fn standing(
    step: &str,
    refusal: Option<(&str, &str, Option<&str>)>,
    until: Option<i64>,
) -> Standing {
    let (word, say, detail) = refusal.map_or((None, None, None), |(w, s, d)| (Some(w), Some(s), d));
    Standing {
        step: step.into(),
        word: word.map(str::to_string),
        say: say.map(str::to_string),
        detail: detail.map(str::to_string),
        until_utc: until,
    }
}

/// A flow of the kernel's own: no plugin, no fields, no manifest. `at` is the step it stands on, none once
/// `done`; the steps before it are done.
fn kernel(
    (form, title, why, act): (&str, &str, &str, &str),
    steps: &[(&str, &str, &str, bool)],
    at: Option<(&str, Option<(&str, &str)>)>,
) -> Flow {
    let stands = at.map(|(id, _)| steps.iter().position(|s| s.0 == id).unwrap_or(0));
    let steps = (steps.iter().enumerate())
        .map(|(i, (id, title, say, yours))| {
            let kind = if form == "vault" {
                StepKind::Vault
            } else {
                StepKind::Do { fields: Vec::new() }
            };
            Step {
                done: stands.is_none_or(|stands| i < stands),
                ..step(id, kind, title, say, None, *yours)
            }
        })
        .collect();
    let at = at.map(|(step, word)| match word {
        Some((word, say)) => standing(step, Some((word, say, None)), None),
        None => standing(step, None, None),
    });
    Flow {
        title: title.into(),
        plugin: None,
        form: form.into(),
        carried: Vec::new(),
        hand: None,
        brief: Brief {
            why: why.into(),
            act: act.into(),
            fields: Vec::new(),
        },
        prompt: None,
        steps,
        done: at.is_none(),
        can: None,
        after: None,
        after_open: None,
        at,
    }
}

/// The vault: `seal` while it is `unsealed`, else `unlock`; done once `unlocked`. Both are the user's.
fn vault(facts: &Facts) -> Flow {
    let state = facts.link["vault"]["state"].as_str();
    let (id, title, say) = if state == Some("unsealed") {
        (
            "seal",
            "Seal your vault",
            "Keys live in the vault, an encrypted file on this device. Seal it once, with a backup password Taji shows once and cannot recover, and by Touch ID or Windows Hello as well where the device has it.",
        )
    } else {
        (
            "unlock",
            "Unlock your vault",
            "The vault locks at each restart and 12 hours after an unlock. Unlock it with your backup password, or Touch ID or Windows Hello in Taji's window. Your agent cannot unlock it.",
        )
    };
    let at = (state != Some("unlocked")).then_some((id, None));
    kernel(
        (
            "vault",
            "Your vault",
            "Your keys, sealed on this device.",
            "Open your vault",
        ),
        &[(id, title, say, true)],
        at,
    )
}

/// The agent's connect: `connect` while no agent platform runs Taji's bridge (standing on `move_first`
/// while this binary must move to Applications first), then `restart` until its first request lands.
fn agent(facts: &Facts) -> Flow {
    let node = facts.agent;
    let connected =
        (node["platforms"].as_array().into_iter().flatten()).any(|p| p["current"] == true);
    let at = if node["first_at"].is_string() {
        None
    } else if !connected {
        Some((
            "connect",
            facts
                .moves
                .then_some(("move_first", crate::wire::agents::MOVE_FIRST)),
        ))
    } else {
        Some(("restart", None))
    };
    kernel(
        (
            "agent",
            "Your agent",
            "Your own agent drives Taji over MCP.",
            "Connect",
        ),
        &[
            (
                "connect",
                "Connect your agent app",
                "Add Taji's MCP bridge to your agent app: it holds nothing and reads Taji over the wire with the agent's own token. Other agents take the same command in their own MCP settings.",
                false,
            ),
            (
                "restart",
                "Start a new session",
                "Restart your agent app, or start a new session in it, so it loads Taji's tools. Its first request shows here.",
                false,
            ),
        ],
        at,
    )
}

/// The first link, before a form is chosen: no steps, `done` once any form but a channel's or the
/// remote-access arm's is, its
/// `prompt` until then. Its chat picks the form with the user and moves onto it by `flow/pass`.
fn first(forms: &[Form], facts: &Facts) -> Flow {
    let done = (forms.iter()).any(|f| !is_channel(f) && !is_remote(f) && done(f, facts));
    let mut flow = kernel(
        (
            "first",
            "Link your first provider",
            "A brokerage or a data provider, its keys sealed on this device.",
            "Link",
        ),
        &[],
        None,
    );
    flow.done = done;
    if !done {
        flow.hand = hand((facts.hand)("first"), "first", &[], None);
        flow.prompt = Some(
            "I want to link my first provider in Taji (flow first). With the taji MCP tools: \
             read flows and link/forms, then ask me one question: which provider and, where it has both, \
             paper or live (paper first; a live form only on my yes). Then call flow/pass \
             {flow: first, to: <form>}, ui_open {form}, and walk that form's flow."
                .into(),
        );
    }
    flow
}

fn is_channel(form: &Form) -> bool {
    form.post
        .as_ref()
        .is_some_and(|p| p.route == "channels/link")
}

fn is_voice(form: &Form) -> bool {
    form.post.as_ref().is_some_and(|p| p.route == "voice/link")
}

fn is_remote(form: &Form) -> bool {
    form.post.as_ref().is_some_and(|p| p.route == "remote/link")
}

fn channel_row<'a>(form: &Form, facts: &'a Facts) -> Option<&'a Value> {
    if !is_channel(form) {
        return None;
    }
    facts
        .channels
        .as_array()?
        .iter()
        .find(|row| row["id"] == form.plugin.as_str())
}

/// The link vocabulary: a refusal word, the step it lands on (`last` is the flow's last step) and the
/// sentence about the form's title. A form's `refusals` say a word first; a word in neither reads as itself.
const WORDS: &[(&str, &str, &str)] = &[
    (
        "invalid_key",
        "type",
        "{title} refused this key. Check it and paste it again.",
    ),
    (
        "rejected",
        "type",
        "{title} refused the key. Check it and paste it again.",
    ),
    (
        "callback",
        "type",
        "The callback must be https://127.0.0.1:<port>, a path after it if you like, exactly as registered with your {title} app.",
    ),
    ("timeout", "sign_in", "The sign-in timed out. Try again."),
    (
        "exchange",
        "sign_in",
        "{title} did not finish the sign-in. Try again.",
    ),
    (
        "register",
        "sign_in",
        "{title} would not start the sign-in. Try again.",
    ),
    ("denied", "sign_in", "The sign-in was declined."),
    ("denied", "type", "{title} refused the login."),
    ("expired", "sign_in", taji_plugin::vendor::SIGN_IN_EXPIRED),
    (
        "unreachable",
        "last",
        "Taji could not reach {title}, so nothing was saved. Try again.",
    ),
    (
        "storage_failed",
        "last",
        "Taji could not save the key. Try again.",
    ),
];

/// The step's `open` as the sheet's button: the kernel's table by its label, else the URL's host.
fn open(to: &str) -> Open {
    Open {
        to: to.into(),
        label: crate::opener::label(to),
    }
}

/// Linked by the facts its seat reads: a channel's row past `unlinked` and
/// `pairing`, a voice provider's row `linked` or `locked`, the remote-access arm `on` or `off` with a phone paired, a
/// venue's record sealed in its env, a data provider's entry holding more than
/// its switch and not expired.
fn done(form: &Form, facts: &Facts) -> bool {
    if form.post.is_none() {
        return false;
    }
    let plugin = form.plugin.as_str();
    if is_channel(form) {
        return channel_row(form, facts)
            .is_some_and(|row| row["state"] == "linked" || row["state"] == "locked");
    }
    if is_voice(form) {
        return (facts.voice.as_array().into_iter().flatten())
            .find(|row| row["id"] == plugin)
            .is_some_and(|row| row["state"] == "linked" || row["state"] == "locked");
    }
    if is_remote(form) {
        return facts.remote.is_some_and(|remote| {
            let node = &remote.node;
            (node["state"] == "on" || node["state"] == "off")
                && node["devices"].as_array().is_some_and(|d| !d.is_empty())
        });
    }
    if Venue::from_wire(plugin).is_some()
        && let Some(env) = form.decl.env
    {
        let env = serde_json::to_value(env).expect("a word");
        return facts.link["venues"][plugin]["sealed"][env.as_str().unwrap_or_default()] == true;
    }
    let entry = &facts.link["data"][plugin];
    entry
        .as_object()
        .is_some_and(|entry| entry.keys().any(|k| k != "enabled"))
        && entry["expired"] != true
}

/// `word`'s row of [`WORDS`] on a step the flow has.
fn words(
    word: &str,
    has: &dyn Fn(&str) -> bool,
) -> Option<&'static (&'static str, &'static str, &'static str)> {
    WORDS
        .iter()
        .find(|(w, step, _)| *w == word && (*step == "last" || has(step)))
}

/// A non-channel form's kept failure: `link.last`'s word, the vendor's own words and the second it
/// ended, where it is the form's record's (a data key's, its plugin), neither `ok` nor `cancelled`,
/// and no later than the flow's `mark` second.
fn refused(
    form: &Form,
    facts: &Facts,
    mark: Option<i64>,
) -> Option<(String, Option<String>, Option<i64>)> {
    let last = &facts.link["last"];
    let record = form.record.as_deref().unwrap_or(&form.plugin);
    if is_channel(form) || last["record"] != record || last["ok"] != false {
        return None;
    }
    let word = last["err"].as_str().filter(|w| *w != "cancelled")?;
    let at = last["at_utc"].as_i64();
    if mark.zip(at).is_some_and(|(mark, at)| mark > at) {
        return None;
    }
    Some((
        word.to_string(),
        last["reason"].as_str().map(str::to_string),
        at,
    ))
}

/// A `sign_in` that lapsed: `due` on a done flow whose venue says `relink` (`until_utc` the second its
/// sign-in dies), or `expired` where its data provider's sign-in was refused as spent.
fn lapsed(form: &Form, facts: &Facts, done: bool, signs_in: bool) -> Option<Standing> {
    let (decl, plugin) = (&form.decl, form.plugin.as_str());
    if !signs_in {
        return None;
    }
    if done && facts.link["venues"][plugin]["relink"] == true {
        let say = decl.relink.as_deref().unwrap_or("due");
        let by = facts.link["venues"][plugin]["refresh_by_utc"].as_i64();
        return Some(standing("sign_in", Some(("due", say, None)), by));
    }
    if facts.link["data"][plugin]["expired"] != true {
        return None;
    }
    let say = (decl.refusals.get("expired").cloned()).unwrap_or_else(|| {
        words("expired", &|step| step == "sign_in").map_or("expired".into(), |(_, _, say)| {
            say.replace("{title}", &decl.title)
        })
    });
    Some(standing("sign_in", Some(("expired", &say, None)), None))
}

fn flow(form: &Form, facts: &Facts) -> Flow {
    let decl = &form.decl;
    let shut = facts.link["vault"]["state"] != "unlocked";
    // A field `on` a step is asked aside by that step: no `type`, no vault, no brief.
    let typed = || decl.fields.iter().filter(|f| f.on.is_none());
    let seals = form.post.is_some() && (form.record.is_some() || typed().next().is_some());
    let mut steps = Vec::new();
    if seals && shut {
        steps.push(step(
            "vault",
            StepKind::Vault,
            "Open your vault",
            "Taji seals your keys in the vault on this device. Seal a new vault, or unlock yours, first.",
            None,
            true,
        ));
    }
    let remote = facts.remote.filter(|_| is_remote(form));
    // The step the arm's link stands on opens the page it asked for.
    let asked = remote.and_then(|r| {
        let to = r.node["open"].as_str()?;
        (r.node["state"] == "linking").then_some((r.said.as_deref()?, to))
    });
    steps.extend(decl.steps.iter().enumerate().map(|(n, s)| {
        let opens = match asked {
            Some((at, to)) if at == s.id => Some(Open {
                to: to.into(),
                // The arm's first step is its sign-in.
                label: if n == 0 {
                    "Sign in".into()
                } else {
                    crate::opener::label(to)
                },
            }),
            _ => s.open.as_deref().map(open),
        };
        let fields = (decl.fields.iter())
            .filter(|f| f.on.as_deref() == Some(s.id.as_str()))
            .map(|f| StepField {
                name: f.name.clone(),
                label: f.label.clone(),
                help: f.help.clone(),
            })
            .collect();
        Step {
            fails: s.fails.clone(),
            ..step(
                &s.id,
                StepKind::Do { fields },
                &s.title,
                &s.say,
                opens,
                s.yours,
            )
        }
    }));
    if typed().next().is_some() {
        steps.push(step(
            "type",
            StepKind::Type,
            &decl.next,
            &decl.lede,
            None,
            false,
        ));
    }
    if decl.pairs && is_remote(form) {
        let mut say =
            "Point your phone's camera at the code, press Pair, then use Face ID.".to_string();
        if let Some(host) = remote.and_then(|r| r.node["host"].as_str()) {
            say.push_str(&format!(
                "\nNo camera? Open {host} on your phone and type the code."
            ));
        }
        steps.push(step(
            "pair",
            StepKind::Pair,
            "Pair your phone",
            &say,
            None,
            true,
        ));
    } else if decl.pairs {
        let say = format!(
            "From your own {} account, send the bot you made the code this sheet shows, in a direct message. It lasts ten minutes.",
            decl.title
        );
        steps.push(step(
            "pair",
            StepKind::Pair,
            "Send the code",
            &say,
            None,
            true,
        ));
    }
    // A public client's sign-in (`kind = "start"`) is OAuth too: its `opens` names the host.
    if decl.kind == LinkKind::Oauth || !form.opens.is_empty() {
        let say = format!("Sign in to {} in your browser.", decl.title);
        steps.push(step(
            "sign_in",
            StepKind::SignIn,
            "Sign in",
            &say,
            None,
            true,
        ));
    }
    let has = |id: &str| steps.iter().any(|s| s.id == id);
    let carried = (facts.carried)(&decl.form);

    let (said, kept) = if is_channel(form) {
        (facts.standing)(&form.plugin).unwrap_or_default()
    } else {
        (None, None)
    };
    let linking = &facts.link["linking"];
    let signing_in = form.record.is_some()
        && linking["record"].as_str() == form.record.as_deref()
        && !linking["url"].is_null()
        && has("sign_in");
    let pairing = channel_row(form, facts).is_some_and(|row| row["state"] == "pairing");
    let done = done(form, facts);
    let stand = |step: &str| standing(step, None, None);
    // A mark naming no step of today's manifest is not read.
    let mark =
        (facts.mark)(&decl.form).filter(|(step, _)| decl.steps.iter().any(|s| s.id == *step));
    let at = if is_remote(form) {
        remote.and_then(|remote| remote_at(decl, remote, &steps))
    } else if let Some(step) = said {
        Some(stand(&step))
    } else if signing_in {
        Some(stand("sign_in"))
    } else if has("vault") {
        Some(stand("vault"))
    } else if !carried.is_empty() && has("type") {
        Some(stand("type"))
    } else if let Some((word, last)) = kept {
        let failed = (decl.steps.iter())
            .find(|s| s.fails.contains(&word))
            .map(|s| s.id.clone());
        let step = failed
            .or(last)
            .or_else(|| steps.first().map(|s| s.id.clone()));
        let say = decl
            .refusals
            .get(&word)
            .cloned()
            .unwrap_or_else(|| word.clone());
        step.map(|step| standing(&step, Some((&word, &say, None)), None))
    } else if let Some((word, reason, at)) = refused(form, facts, mark.as_ref().map(|m| m.1)) {
        let words = words(&word, &has);
        let step = (decl.steps.iter())
            .find(|s| s.fails.contains(&word))
            .map(|s| s.id.clone())
            .or_else(|| {
                words
                    .map(|(_, step, _)| *step)
                    .filter(|step| *step != "last")
                    .map(str::to_string)
            })
            .or_else(|| steps.last().map(|s| s.id.clone()));
        let say = (decl.refusals.get(&word).cloned())
            .or_else(|| words.map(|(_, _, say)| say.replace("{title}", &decl.title)))
            .unwrap_or_else(|| word.clone());
        let until = (at.zip(decl.holds.get(&word)))
            .map(|(at, hold)| at + i64::try_from(*hold).unwrap_or(i64::MAX));
        step.map(|step| standing(&step, Some((&word, &say, reason.as_deref())), until))
    } else if has("pair") && pairing {
        Some(stand("pair"))
    } else if let Some(lapsed) = lapsed(form, facts, done, has("sign_in")) {
        Some(lapsed)
    } else if !done
        && let Some((marked, at)) = &mark
        && let Some(i) = steps.iter().position(|s| s.id == *marked)
        && let Some(next) = steps.get(i + 1)
    {
        let wait = (decl.steps.iter().find(|s| s.id == next.id)).and_then(|s| s.wait_s);
        Some(standing(
            &next.id,
            None,
            wait.map(|wait| at + i64::try_from(wait).unwrap_or(i64::MAX)),
        ))
    } else {
        None
    };

    let stands = at
        .as_ref()
        .map(|at| (steps.iter()).position(|s| s.id == at.step).unwrap_or(0));
    for (i, s) in steps.iter_mut().enumerate() {
        s.done = stands.map_or(done, |stands| i < stands);
    }
    let prompt = (!done && carried.is_empty()).then(|| prompt(&decl.title, &decl.form));
    Flow {
        title: decl.title.clone(),
        plugin: Some(form.plugin.clone()),
        form: decl.form.clone(),
        carried,
        hand: if done {
            None
        } else {
            hand((facts.hand)(&decl.form), &decl.form, &steps, at.as_ref())
        },
        brief: Brief {
            why: decl.brief.why.clone(),
            act: decl.act.clone(),
            fields: typed()
                .map(|f| BriefField {
                    name: f.name.clone(),
                    label: f.label.clone(),
                    secret: f.kind == FieldKind::Secret,
                })
                .collect(),
        },
        prompt,
        steps,
        done,
        can: if done {
            (facts.can)(&form.plugin)
        } else {
            None
        },
        after: decl.after.clone(),
        after_open: (decl.after_open.as_ref()).map(|a| Open {
            to: a.to.clone(),
            label: a.label.clone(),
        }),
        at,
    }
}

/// Where the remote-access arm's form stands ([`Flow::at`]).
fn remote_at(
    decl: &taji_plugin::LinkDecl,
    remote: &RemoteStanding,
    steps: &[Step],
) -> Option<Standing> {
    let node = &remote.node;
    let said = (remote.said.as_deref()).filter(|said| steps.iter().any(|s| s.id == *said));
    let first = || steps.first().map(|s| s.id.as_str());
    if node["state"] == "linking" {
        return said.or_else(first).map(|step| standing(step, None, None));
    }
    if let Some(error) = node["error"].as_str() {
        return match decl.refusals.get(error) {
            Some(say) => (decl.steps.iter())
                .find(|s| s.fails.iter().any(|w| w == error))
                .map(|s| s.id.as_str())
                .or(said)
                .or_else(first)
                .map(|step| standing(step, Some((error, say, None)), None)),
            None => (said.or_else(first))
                .map(|step| standing(step, Some(("remote", error, None)), None)),
        };
    }
    (node["state"] == "on" && !remote.paired).then(|| standing("pair", None, None))
}

/// A flow's hand off its chat's `(hand, need)`, on a flow not `done`: `flow` its id; a running turn is
/// `needs_you` while `flow/need` is set or the standing step (`at.step`, else the first not `done`) is the
/// user's, and an ended turn always is, `why` that step's title; any other state stays as the chat's.
fn hand(
    served: Option<(Hand, bool)>,
    id: &str,
    steps: &[Step],
    at: Option<&Standing>,
) -> Option<Hand> {
    let (mut hand, need) = served?;
    let standing = match at {
        Some(at) => steps.iter().find(|s| s.id == at.step),
        None => steps.iter().find(|s| !s.done),
    };
    let yours = standing.is_some_and(|s| s.yours);
    if (hand.state == HandState::Working && (need || yours)) || hand.state == HandState::Done {
        hand.state = HandState::NeedsYou;
        hand.why = standing.map(|s| s.title.clone());
    }
    hand.flow = Some(id.into());
    Some(hand)
}

/// The short prompt the sheet hands to the Agent panel.
fn prompt(title: &str, id: &str) -> String {
    format!(
        "I want to link {title} in Taji. Do the steps you can and walk me through mine; \
         never do a step that is mine. With the taji MCP tools: describe read/flows, then read it \
         with flow={id}; a step waiting or failed stands on read/remote, read/channels or \
         read/link. A secret you make goes to flow/secret, never into chat."
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Map, json};
    use taji_plugin::{Build, Manifest, Plugin};

    use super::*;
    use crate::entitlements::forms::{Post, PostBody};
    use crate::plugin::Registry;
    use crate::wire::to_wire;

    const BRIEF: &str =
        "brief = { why = \"Why.\", reads = \"Reads.\", never = \"Never.\", need = \"Need.\" }";

    /// A form `form` of `kind`, its `extra` lines after the words.
    fn decl(form: &str, kind: &str, extra: &str) -> taji_plugin::LinkDecl {
        let manifest = Manifest::parse(&format!(
            "id = \"{form}\"\nname = \"Hi\"\nversion = \"0.1.0\"\n[[link]]\nform = \"{form}\"\nkind = \"{kind}\"\n\
             group = \"Channels\"\ntitle = \"Hi\"\nlede = \"Lede.\"\nnext = \"Paste the key\"\nrisk = \"Risk.\"\n\
             act = \"Link\"\n{BRIEF}\n{extra}"
        ));
        manifest.link.into_iter().next().expect("a form")
    }

    const CHAT: &str = r#"steps = [
  { id = "access", title = "Access", say = "Turn it on.", open = "settings:full-disk-access", fails = ["access"] },
  { id = "chat", title = "Chat", say = "Text yourself.", open = "app:messages", fails = ["no_chat"] },
  { id = "send", title = "Send", say = "Allow it.", open = "settings:automation", fails = ["automation"] },
]
[link.refusals]
access = "No access."
no_chat = "No chat with yourself yet."
automation = "No control."
"#;

    fn channel(form: &str, decl: taji_plugin::LinkDecl) -> Form {
        Form {
            plugin: form.into(),
            decl,
            post: Some(Post {
                route: "channels/link".into(),
                body: PostBody {
                    channel: Some(form.into()),
                    ..PostBody::default()
                },
            }),
            again: None,
            record: None,
            opens: Vec::new(),
            hosts: Vec::new(),
        }
    }

    fn of_carried(
        form: &Form,
        link: &Value,
        state: &str,
        standing: (Option<String>, Option<KeptFailure>),
        carried: &[&str],
    ) -> Value {
        let rows = json!([{ "id": form.plugin, "state": state }]);
        let standing = move |_: &str| Some(standing.clone());
        let expected_form = form.decl.form.clone();
        let names: Vec<String> = carried.iter().map(|s| (*s).to_string()).collect();
        to_wire(flow(
            form,
            &Facts {
                link,
                channels: &rows,
                voice: &json!([]),
                standing: &standing,
                remote: None,
                carried: &move |id| {
                    if id == expected_form {
                        names.clone()
                    } else {
                        Vec::new()
                    }
                },
                mark: &|_| None,
                can: &|_| None,
                hand: &|_| None,
                agent: &Value::Null,
                moves: false,
            },
        ))
    }

    fn of(
        form: &Form,
        link: &Value,
        state: &str,
        standing: (Option<String>, Option<KeptFailure>),
    ) -> Value {
        of_carried(form, link, state, standing, &[])
    }

    /// Claude Code's chat `s` in `state`, saying `why`.
    fn hand_of(state: HandState, why: Option<&str>) -> Hand {
        Hand {
            session: "s".into(),
            agent: "claude".into(),
            name: "Claude Code".into(),
            state,
            why: why.map(str::to_string),
            last: None,
            flow: None,
        }
    }

    fn unlocked() -> Value {
        json!({ "vault": { "state": "unlocked" }, "linking": { "record": null, "url": null } })
    }

    fn kinds(flow: &Value) -> Vec<(&str, &str, bool)> {
        (flow["steps"].as_array().unwrap().iter())
            .map(|s| {
                (
                    s["id"].as_str().unwrap(),
                    s["kind"].as_str().unwrap(),
                    s["done"] == true,
                )
            })
            .collect()
    }

    /// A manifest declaring two plain steps and a key, served off a registry.
    struct Plain;
    impl Plugin for Plain {
        fn manifest(&self) -> Manifest {
            Manifest::parse(&format!(
                r#"id = "plain"
name = "Plain"
version = "0.1.0"
[[link]]
form = "plain"
kind = "fields"
group = "Data"
title = "Plain"
lede = "Paste the key."
next = "Paste the key"
risk = "No money."
act = "Link"
{BRIEF}
fields = [{{ name = "key", label = "API key", kind = "secret" }}]
steps = [
  {{ id = "account", title = "Make an account", say = "Sign up.", open = "https://example.com/signup" }},
  {{ id = "keys", title = "Make a key", say = "Generate one." }},
]
"#
            ))
        }
        fn build(&self, _: &mut Build) {}
    }

    #[test]
    fn a_manifests_plain_steps_are_served_before_its_type() {
        let (wake, _lanes) = crate::data::wake_lanes();
        let mut registry = Registry::default();
        registry.add(Arc::new(Plain), &wake, None);
        let link = unlocked();
        let none = |_: &str| None;
        let flows = to_wire(read(
            &registry,
            &Facts {
                link: &link,
                channels: &json!([]),
                voice: &json!([]),
                standing: &none,
                remote: None,
                carried: &|_| Vec::new(),
                mark: &|_| None,
                can: &|_| None,
                hand: &|_| None,
                agent: &Value::Null,
                moves: false,
            },
        ));
        let plain = &flows["plain"];
        assert_eq!(
            kinds(plain),
            [
                ("account", "do", false),
                ("keys", "do", false),
                ("type", "type", false)
            ]
        );
        assert_eq!(plain["done"], false);
        assert!(plain["at"].is_null());
        assert_eq!(
            (plain["title"].as_str(), plain["plugin"].as_str()),
            (Some("Plain"), Some("plain"))
        );
        assert_eq!(
            plain["steps"][0]["open"],
            json!({ "to": "https://example.com/signup", "label": "Open example.com" })
        );
        assert!(plain["steps"][1]["open"].is_null());
        assert_eq!(plain["steps"][2]["title"], "Paste the key");
    }

    #[test]
    fn a_flow_serves_its_forms_brief_its_after_its_opens_by_label_and_the_names_it_carries() {
        let fields = "[[link.fields]]\nname = \"key\"\nlabel = \"API key\"\nkind = \"secret\"\n\
                      [[link.fields]]\nname = \"host\"\nlabel = \"Host\"\nkind = \"text\"\n";
        let form = channel("keyed", decl("keyed", "fields", fields));
        assert_eq!(
            of(&form, &unlocked(), "unlinked", (None, None))["brief"],
            json!({
                "why": "Why.",
                "act": "Link",
                "fields": [
                    { "name": "key", "label": "API key", "secret": true },
                    { "name": "host", "label": "Host", "secret": false },
                ],
            })
        );

        for (extra, after) in [
            ("after = \"Message the bot.\"", json!("Message the bot.")),
            ("", Value::Null),
        ] {
            let form = channel("chat", decl("chat", "start", extra));
            assert_eq!(
                of(&form, &unlocked(), "linked", (None, None))["after"],
                after
            );
        }

        let form = channel("chat", decl("chat", "start", CHAT));
        let flow = of(&form, &unlocked(), "linked", (None, None));
        let labels: Vec<_> = (flow["steps"].as_array().unwrap().iter())
            .map(|s| s["open"]["label"].as_str().unwrap())
            .collect();
        assert_eq!(
            labels,
            [
                "Open System Settings",
                "Open Messages",
                "Open System Settings"
            ]
        );

        let form = channel("bot", decl("bot", "fields", PAIRING));
        for carried in [&[][..], &["token"][..]] {
            assert_eq!(
                of_carried(&form, &unlocked(), "unlinked", (None, None), carried)["carried"],
                json!(carried)
            );
        }
    }

    /// An `at` with no vendor's words and no time: its step, and a refusal's word and sentence.
    fn stands(step: &str, refusal: Option<(&str, &str)>) -> Value {
        let (word, say) = refusal.unzip();
        json!({ "step": step, "word": word, "say": say, "detail": null, "until_utc": null })
    }

    /// The first that holds: the step the arm last said, the vault, a carried field, a kept refusal,
    /// the pairing, else nowhere.
    #[test]
    fn a_channels_flow_stands_on_the_first_that_holds() {
        let chat = channel("chat", decl("chat", "start", CHAT));
        let bot = channel("bot", decl("bot", "fields", PAIRING));
        let token = format!(
            "{CHAT}\n[[link.fields]]\nname = \"token\"\nlabel = \"Token\"\nkind = \"secret\"\n"
        );
        let keyed = channel("keyed", decl("keyed", "fields", &token));
        let kept = |word: &str, last: Option<&str>| -> Option<KeptFailure> {
            Some((word.into(), last.map(str::to_string)))
        };
        let chats = &["access", "chat", "send"][..];
        let bots = &["app", "install", "type", "pair"][..];
        // Each row: the vault, the channel's row, `(in-flight step, kept failure)`, the carried names; then
        // `at`, whether the flow is done, its steps and how many of them are.
        for (case, form, vault, state, standing, carried, at, done, steps, past) in [
            (
                "linked, nothing kept",
                &chat,
                "unlocked",
                "linked",
                (None, None),
                &[][..],
                Value::Null,
                true,
                chats,
                3,
            ),
            (
                "pairing, on a form with no pair step",
                &chat,
                "unlocked",
                "pairing",
                (None, None),
                &[][..],
                Value::Null,
                false,
                chats,
                0,
            ),
            (
                "a kept word, on the step it fails, over a linked row",
                &chat,
                "unlocked",
                "linked",
                (None, kept("no_chat", Some("access"))),
                &[][..],
                stands("chat", Some(("no_chat", "No chat with yourself yet."))),
                true,
                chats,
                1,
            ),
            (
                "a kept word no step fails, on the step last said",
                &chat,
                "unlocked",
                "unlinked",
                (None, kept("odd", Some("send"))),
                &[][..],
                stands("send", Some(("odd", "odd"))),
                false,
                chats,
                2,
            ),
            (
                "a kept word no step fails, none said, on the first",
                &chat,
                "unlocked",
                "unlinked",
                (None, kept("odd", None)),
                &[][..],
                stands("access", Some(("odd", "odd"))),
                false,
                chats,
                0,
            ),
            (
                "a link in flight, on its said step over the refusal kept before it",
                &chat,
                "unlocked",
                "unlinked",
                (Some("send".to_string()), kept("no_chat", Some("chat"))),
                &[][..],
                stands("send", None),
                false,
                chats,
                2,
            ),
            (
                "a sealing form on a shut vault",
                &keyed,
                "locked",
                "unlinked",
                (None, None),
                &[][..],
                stands("vault", None),
                false,
                &["vault", "access", "chat", "send", "type"][..],
                0,
            ),
            (
                "a form that seals nothing has no vault step",
                &chat,
                "locked",
                "unlinked",
                (None, None),
                &[][..],
                Value::Null,
                false,
                chats,
                0,
            ),
            (
                "a carried field, over a kept refusal and the pairing",
                &bot,
                "unlocked",
                "pairing",
                (None, kept("invalid_key", Some("type"))),
                &["token"][..],
                stands("type", None),
                false,
                bots,
                2,
            ),
            (
                "a shut vault, over a carried field and a kept refusal",
                &bot,
                "locked",
                "unlinked",
                (None, kept("invalid_key", Some("type"))),
                &["token"][..],
                stands("vault", None),
                false,
                &["vault", "app", "install", "type", "pair"][..],
                0,
            ),
            (
                "pairing",
                &bot,
                "unlocked",
                "pairing",
                (None, None),
                &[][..],
                stands("pair", None),
                false,
                bots,
                3,
            ),
            (
                "a kept refusal, over the pairing",
                &bot,
                "unlocked",
                "pairing",
                (None, kept("invalid_key", Some("type"))),
                &[][..],
                stands("type", Some(("invalid_key", "Refused."))),
                false,
                bots,
                2,
            ),
        ] {
            let mut link = unlocked();
            link["vault"]["state"] = json!(vault);
            let flow = of_carried(form, &link, state, standing, carried);
            assert_eq!(flow["at"], at, "{case}");
            assert_eq!(flow["done"], done, "{case}");
            let want: Vec<(&str, &str, bool)> = (steps.iter().enumerate())
                .map(|(i, step)| {
                    let kind = match *step {
                        "vault" | "type" | "pair" => *step,
                        _ => "do",
                    };
                    (*step, kind, i < past)
                })
                .collect();
            assert_eq!(kinds(&flow), want, "{case}");
        }
    }

    #[test]
    fn a_sign_in_in_flight_stands_on_sign_in() {
        let mut form = channel("hi", decl("hi", "oauth", ""));
        form.post = Some(Post {
            route: "link/plugin/oauth".into(),
            body: PostBody {
                plugin: Some("hi".into()),
                ..PostBody::default()
            },
        });
        form.record = Some("hi".into());
        let mut link = unlocked();
        link["linking"] = json!({ "record": "hi", "url": "https://hi.example/authorize" });
        let flow = of(&form, &link, "unlinked", (None, None));
        assert_eq!(kinds(&flow), [("sign_in", "sign_in", false)]);
        assert_eq!(flow["at"]["step"], "sign_in");
        link["linking"]["url"] = Value::Null;
        assert!(of(&form, &link, "unlinked", (None, None))["at"].is_null());
        link["data"] = json!({ "hi": { "method": "oauth", "expired": false } });
        assert_eq!(of(&form, &link, "unlinked", (None, None))["done"], true);
        // A public client's sign-in, kind `start`, names its host in `opens`.
        let mut public = channel("hi", decl("hi", "start", ""));
        public.opens = vec!["hi.example".into()];
        assert_eq!(
            kinds(&of(&public, &link, "unlinked", (None, None))),
            [("sign_in", "sign_in", false)]
        );
    }

    const PAIRING: &str = r#"pairs = true
steps = [
  { id = "app", title = "Make", say = "Create it." },
  { id = "install", title = "Install", say = "Authorize it.", yours = true },
]
fields = [{ name = "token", label = "Bot token", kind = "secret" }]
[link.refusals]
invalid_key = "Refused."
"#;

    #[test]
    fn a_flows_steps_are_the_vault_its_manifests_type_pair_and_sign_in_each_yours_by_its_kind() {
        let key = "fields = [{ name = \"key\", label = \"Key\", kind = \"secret\" }]";
        let plain = channel("plain", decl("plain", "fields", key));
        let bot = channel("bot", decl("bot", "fields", PAIRING));
        let oauth = channel("hi", decl("hi", "oauth", ""));
        for (form, vault, steps) in [
            (&plain, "unlocked", &[("type", "type", false)][..]),
            (
                &bot,
                "unlocked",
                &[
                    ("app", "do", false),
                    ("install", "do", true),
                    ("type", "type", false),
                    ("pair", "pair", true),
                ][..],
            ),
            (
                &bot,
                "locked",
                &[
                    ("vault", "vault", true),
                    ("app", "do", false),
                    ("install", "do", true),
                    ("type", "type", false),
                    ("pair", "pair", true),
                ][..],
            ),
            (&oauth, "unlocked", &[("sign_in", "sign_in", true)][..]),
        ] {
            let mut link = unlocked();
            link["vault"]["state"] = json!(vault);
            let flow = of(form, &link, "unlinked", (None, None));
            let served: Vec<_> = (flow["steps"].as_array().unwrap().iter())
                .map(|s| {
                    assert_eq!(s["done"], false, "{s}");
                    (
                        s["id"].as_str().unwrap(),
                        s["kind"].as_str().unwrap(),
                        s["yours"].as_bool().unwrap(),
                    )
                })
                .collect();
            assert_eq!(served, steps, "{} {vault}", form.plugin);
        }

        assert_eq!(
            of(&bot, &unlocked(), "unlinked", (None, None))["steps"][3],
            json!({
                "id": "pair",
                "kind": "pair",
                "title": "Send the code",
                "say": "From your own Hi account, send the bot you made the code this sheet shows, in a direct message. It lasts ten minutes.",
                "open": null,
                "fails": [],
                "yours": true,
                "done": false,
            })
        );
        let linked = of(&bot, &unlocked(), "linked", (None, None));
        assert_eq!(linked["done"], true);
        assert_eq!(linked["steps"][3]["done"], true);
    }

    #[test]
    fn a_linked_voice_row_makes_its_flow_done() {
        let form = Form {
            post: Some(Post {
                route: "voice/link".into(),
                body: PostBody {
                    provider: Some("talk".into()),
                    ..PostBody::default()
                },
            }),
            ..channel("talk", decl("talk", "fields", ""))
        };
        let done = |state: &str| {
            let rows = json!([{ "id": "talk", "state": state }]);
            to_wire(flow(
                &form,
                &Facts {
                    link: &unlocked(),
                    channels: &json!([]),
                    voice: &rows,
                    standing: &|_| None,
                    remote: None,
                    carried: &|_| Vec::new(),
                    mark: &|_| None,
                    can: &|_| None,
                    hand: &|_| None,
                    agent: &Value::Null,
                    moves: false,
                },
            ))["done"]
                .clone()
        };
        assert_eq!(done("unlinked"), false);
        assert_eq!(done("linked"), true);
        assert_eq!(done("locked"), true);
    }

    #[test]
    fn a_flows_prompt_names_its_title_and_id_in_500_bytes_until_it_is_done_or_carries_a_field() {
        let mut discord = decl("discord", "fields", PAIRING);
        discord.title = "Discord".into();
        assert_eq!(
            of(
                &channel("discord", discord),
                &unlocked(),
                "unlinked",
                (None, None)
            )["prompt"],
            "I want to link Discord in Taji. Do the steps you can and walk me through mine; \
             never do a step that is mine. With the taji MCP tools: describe read/flows, then read it \
             with flow=discord; a step waiting or failed stands on read/remote, read/channels or \
             read/link. A secret you make goes to flow/secret, never into chat."
        );

        let id = "a".repeat(20);
        let mut long = decl(&id, "fields", PAIRING);
        long.title = "T".repeat(80);
        let flow = of(&channel(&id, long), &unlocked(), "unlinked", (None, None));
        let prompt = flow["prompt"].as_str().expect("a prompt");
        assert!(
            prompt.len() <= 500,
            "prompt was {} bytes: {prompt}",
            prompt.len()
        );

        // Every step the user's own: it asks the agent to guide.
        let yours_only = r#"steps = [
  { id = "access", title = "Access", say = "Turn it on.", yours = true },
  { id = "send", title = "Send", say = "Allow it.", yours = true },
]"#;
        let manual = channel("imessage", decl("imessage", "start", yours_only));
        let prompt = of(&manual, &unlocked(), "unlinked", (None, None))["prompt"].clone();
        let prompt = prompt.as_str().expect("a prompt");
        assert!(prompt.contains("walk me through mine") && prompt.contains("read/remote"));
        // A shut `vault` (`yours: true`) stands first and keeps it too.
        let mut shut = unlocked();
        shut["vault"]["state"] = json!("locked");
        let bot = channel("bot", decl("bot", "fields", PAIRING));
        assert!(of(&bot, &shut, "unlinked", (None, None))["prompt"].is_string());

        assert!(of(&bot, &unlocked(), "linked", (None, None))["prompt"].is_null());
        // Even with a kept failure holding `at` before the end, `done` suppresses `prompt`.
        let kept = Some(("invalid_key".to_string(), Some("type".to_string())));
        let flow = of(&bot, &unlocked(), "linked", (None, kept));
        assert_eq!(flow["done"], true);
        assert!(flow["prompt"].is_null());

        let flow = of_carried(&bot, &unlocked(), "unlinked", (None, None), &["token"]);
        assert!(flow["prompt"].is_null());
    }

    const KEY: &str = "fields = [{ name = \"key\", label = \"API key\", kind = \"secret\" }]";

    /// A form off `link/data/link` whose link record is `record`.
    fn linked(decl: taji_plugin::LinkDecl, record: Option<&str>) -> Form {
        let mut form = channel(&decl.form.clone(), decl);
        form.post = Some(Post {
            route: "link/data/link".into(),
            body: PostBody::default(),
        });
        form.record = record.map(str::to_string);
        form
    }

    fn with_last(record: &str, err: Option<&str>, reason: Option<&str>) -> Value {
        let mut link = unlocked();
        link["last"] = json!({
            "verb": "data/link", "record": record, "at_utc": failed_at(),
            "ok": err.is_none(), "err": err, "reason": reason, "accounts": [],
        });
        link
    }

    fn at_of(form: &Form, link: &Value) -> Value {
        of(form, link, "unlinked", (None, None))["at"].clone()
    }

    /// The step whose `fails` holds the word, else where the vocabulary places it, `last` the flow's
    /// last; the form's own sentence, else the vocabulary's, else the word.
    #[test]
    fn a_kept_refusal_stands_where_the_manifest_or_the_vocabulary_places_its_word() {
        let extra = format!(
            "{KEY}\nsteps = [{{ id = \"keys\", title = \"Keys\", say = \"Make.\", fails = [\"rejected\"] }}]\n\
             [link.refusals]\nrejected = \"Check the pair.\"\n"
        );
        let typed = linked(decl("hi", "fields", KEY), None);
        let both = linked(decl("hi", "oauth", KEY), None);
        let own = linked(decl("hi", "fields", &extra), None);
        let unreachable = "Taji could not reach Hi, so nothing was saved. Try again.";
        for (form, word, reason, step, say) in [
            (
                &typed,
                "rejected",
                Some("Invalid API key"),
                "type",
                "Hi refused the key. Check it and paste it again.",
            ),
            (
                &typed,
                "invalid_key",
                None,
                "type",
                "Hi refused this key. Check it and paste it again.",
            ),
            (&typed, "odd", None, "type", "odd"),
            (
                &typed,
                "denied",
                Some("bad login"),
                "type",
                "Hi refused the login.",
            ),
            (&typed, "unreachable", None, "type", unreachable),
            (&own, "rejected", Some("no"), "keys", "Check the pair."),
            (&own, "rejected", None, "keys", "Check the pair."),
            (
                &own,
                "invalid_key",
                None,
                "type",
                "Hi refused this key. Check it and paste it again.",
            ),
            (
                &both,
                "timeout",
                None,
                "sign_in",
                "The sign-in timed out. Try again.",
            ),
            (
                &both,
                "exchange",
                None,
                "sign_in",
                "Hi did not finish the sign-in. Try again.",
            ),
            (
                &both,
                "register",
                None,
                "sign_in",
                "Hi would not start the sign-in. Try again.",
            ),
            (
                &both,
                "denied",
                None,
                "sign_in",
                "The sign-in was declined.",
            ),
            (
                &both,
                "denied",
                Some("bad login"),
                "sign_in",
                "The sign-in was declined.",
            ),
            (
                &both,
                "callback",
                None,
                "type",
                "The callback must be https://127.0.0.1:<port>, a path after it if you like, exactly as registered with your Hi app.",
            ),
            (&both, "unreachable", None, "sign_in", unreachable),
            (
                &both,
                "storage_failed",
                None,
                "sign_in",
                "Taji could not save the key. Try again.",
            ),
        ] {
            assert_eq!(
                at_of(form, &with_last("hi", Some(word), reason)),
                json!({ "step": step, "word": word, "say": say, "detail": reason, "until_utc": null }),
                "{word}"
            );
        }
    }

    #[test]
    fn a_kept_refusal_is_the_forms_own_a_real_failure_and_after_the_vault_and_a_carried_field() {
        let live = linked(decl("hi", "fields", KEY), Some("hi-live"));
        assert!(at_of(&live, &with_last("hi", Some("rejected"), None)).is_null());
        assert_eq!(
            at_of(&live, &with_last("hi-live", Some("rejected"), None))["word"],
            "rejected"
        );
        assert!(at_of(&live, &with_last("hi-live", None, None)).is_null());
        assert!(at_of(&live, &with_last("hi-live", Some("cancelled"), None)).is_null());

        let form = linked(decl("hi", "fields", KEY), None);
        let mut link = with_last("hi", Some("rejected"), None);
        assert_eq!(
            of_carried(&form, &link, "unlinked", (None, None), &["key"])["at"],
            stands("type", None)
        );
        link["vault"]["state"] = json!("locked");
        assert_eq!(at_of(&form, &link), stands("vault", None));
    }

    #[test]
    fn a_lapsed_sign_in_stands_on_sign_in_due_while_done_and_expired_while_not() {
        let extra = "env = \"live\"\nrelink = \"Your sign-in lasts 7 days and is due\"";
        Venue::register("schwab").expect("a venue id");
        let form = linked(decl("schwab", "oauth", extra), Some("schwab"));
        let mut link = unlocked();
        for by in [Value::Null, json!(1_795_000_000_i64)] {
            link["venues"] = json!({ "schwab": {
                "sealed": { "live": true }, "relink": true, "refresh_by_utc": by,
            } });
            assert_eq!(
                at_of(&form, &link),
                json!({
                    "step": "sign_in", "word": "due",
                    "say": "Your sign-in lasts 7 days and is due", "detail": null, "until_utc": by,
                })
            );
        }
        link["venues"] = json!({ "schwab": { "sealed": { "live": true }, "relink": false } });
        assert!(at_of(&form, &link).is_null());
        // Not done, a lapsing sign-in has nothing to say it is due.
        link["venues"] = json!({ "schwab": { "sealed": { "live": false }, "relink": true } });
        assert!(at_of(&form, &link).is_null());

        let own = "[link.refusals]\nexpired = \"Sign in to Hi.\"\n";
        for (extra, say) in [
            ("", "Your Hi sign-in expired. Sign in again."),
            (own, "Sign in to Hi."),
        ] {
            let form = linked(decl("hi", "oauth", extra), Some("hi"));
            let mut link = unlocked();
            link["data"] = json!({ "hi": { "method": "oauth", "expired": true } });
            let flow = of(&form, &link, "unlinked", (None, None));
            assert_eq!(flow["at"], stands("sign_in", Some(("expired", say))));
            assert_eq!(flow["done"], false);
        }
    }

    /// `form`'s flow with its mark `(step, at_utc)`.
    fn of_marked(form: &Form, link: &Value, mark: Option<(&str, i64)>) -> Value {
        let mark = mark.map(|(step, at)| (step.to_string(), at));
        to_wire(flow(
            form,
            &Facts {
                link,
                channels: &json!([]),
                voice: &json!([]),
                standing: &|_| None,
                remote: None,
                carried: &|_| Vec::new(),
                mark: &move |_| mark.clone(),
                can: &|_| None,
                hand: &|_| None,
                agent: &Value::Null,
                moves: false,
            },
        ))
    }

    const REVIEW: &str = r#"steps = [
  { id = "developer", title = "Register", say = "Sign up.", yours = true },
  { id = "app", title = "App", say = "Create it." },
  { id = "review", title = "Wait", say = "Schwab reviews it.", wait_s = 172800 },
]
fields = [{ name = "key", label = "API key", kind = "secret" }]
holds = { rejected = 3600 }
[link.refusals]
rejected = "Refused."
"#;

    /// The second `with_last` fails at.
    fn failed_at() -> i64 {
        1_795_003_200
    }

    /// A mark no later than the failure leaves a refusal standing; a later one passes it to the
    /// step after the mark.
    #[test]
    fn a_mark_stands_on_its_next_step_with_that_steps_wait_and_a_hold_times_a_refusal() {
        let form = linked(decl("hi", "fields", REVIEW), None);
        let failed = failed_at();
        let rejected = with_last("hi", Some("rejected"), None);
        let invalid = with_last("hi", Some("invalid_key"), None);
        let mut done = unlocked();
        done["data"] = json!({ "hi": { "method": "key" } });
        let at = |step: &str, refusal, until: Option<i64>| {
            let mut at = stands(step, refusal);
            at["until_utc"] = json!(until);
            at
        };
        let refused = Some(("rejected", "Refused."));
        for (case, link, mark, want) in [
            (
                "a step that waits, from the mark",
                &unlocked(),
                Some(("app", 1_000)),
                at("review", None, Some(1_000 + 172_800)),
            ),
            (
                "a step with no wait",
                &unlocked(),
                Some(("developer", 1_000)),
                at("app", None, None),
            ),
            ("no mark", &unlocked(), None, Value::Null),
            (
                "a mark naming no step of today's manifest",
                &unlocked(),
                Some(("gone", 1_000)),
                Value::Null,
            ),
            (
                "a done flow has no next step",
                &done,
                Some(("app", 1_000)),
                Value::Null,
            ),
            (
                "a refusal the form holds",
                &rejected,
                None,
                at("type", refused, Some(failed + 3_600)),
            ),
            (
                "a word with no hold",
                &invalid,
                None,
                at(
                    "type",
                    Some((
                        "invalid_key",
                        "Hi refused this key. Check it and paste it again.",
                    )),
                    None,
                ),
            ),
            (
                "a mark no later than the failure",
                &rejected,
                Some(("app", failed)),
                at("type", refused, Some(failed + 3_600)),
            ),
            (
                "a mark after the failure",
                &rejected,
                Some(("app", failed + 1)),
                at("review", None, Some(failed + 1 + 172_800)),
            ),
        ] {
            assert_eq!(of_marked(&form, link, mark)["at"], want, "{case}");
        }
        assert_eq!(
            kinds(&of_marked(&form, &unlocked(), Some(("app", 1_000)))),
            [
                ("developer", "do", true),
                ("app", "do", true),
                ("review", "do", false),
                ("type", "type", false),
            ]
        );
    }

    /// `form`'s flow with `can` answering `words` for any plugin.
    fn of_can(form: &Form, link: &Value, words: Option<Classes>) -> Value {
        to_wire(flow(
            form,
            &Facts {
                link,
                channels: &json!([]),
                voice: &json!([]),
                standing: &|_| None,
                remote: None,
                carried: &|_| Vec::new(),
                mark: &|_| None,
                can: &move |_| words.clone(),
                hand: &|_| None,
                agent: &Value::Null,
                moves: false,
            },
        ))
    }

    #[test]
    fn a_done_flow_serves_what_its_plan_grants_and_an_undone_one_null() {
        let form = linked(decl("hi", "fields", KEY), None);
        let words = Classes::from([
            (
                "equity".into(),
                Some(crate::entitlements::link::Access::Delayed),
            ),
            (
                "option".into(),
                Some(crate::entitlements::link::Access::Refused),
            ),
            ("future".into(), None),
        ]);
        let mut link = unlocked();
        assert_eq!(
            of_can(&form, &link, Some(words.clone()))["can"],
            Value::Null
        );
        link["data"] = json!({ "hi": { "method": "key" } });
        assert_eq!(
            of_can(&form, &link, Some(words))["can"],
            json!({ "equity": "delayed", "option": "refused", "future": null })
        );
        // A done flow whose plugin serves no bars has none to say.
        assert_eq!(of_can(&form, &link, None)["can"], Value::Null);
    }

    fn kernel_flow(id: &str, link: &Value, agent: &Value, moves: bool) -> Value {
        let facts = Facts {
            link,
            channels: &json!([]),
            voice: &json!([]),
            standing: &|_| None,
            remote: None,
            carried: &|_| Vec::new(),
            mark: &|_| None,
            can: &|_| None,
            hand: &|_| None,
            agent,
            moves,
        };
        to_wire(read(&Registry::default(), &facts))[id].clone()
    }

    fn vault_in(state: &str) -> Value {
        let mut link = unlocked();
        link["vault"]["state"] = json!(state);
        kernel_flow("vault", &link, &Value::Null, false)
    }

    #[test]
    fn the_vault_flow_seals_while_unsealed_then_unlocks_and_is_done_once_open() {
        let sealing = vault_in("unsealed");
        assert_eq!(kinds(&sealing), [("seal", "vault", false)]);
        assert_eq!(sealing["steps"][0]["title"], "Seal your vault");
        assert_eq!(sealing["steps"][0]["yours"], true);
        assert_eq!(sealing["done"], false);
        assert_eq!(
            sealing["at"],
            json!({ "step": "seal", "word": null, "say": null, "detail": null, "until_utc": null })
        );
        assert_eq!(sealing["plugin"], Value::Null);
        let locked = vault_in("locked");
        assert_eq!(kinds(&locked), [("unlock", "vault", false)]);
        assert_eq!(locked["at"]["step"], "unlock");
        let open = vault_in("unlocked");
        assert_eq!(kinds(&open), [("unlock", "vault", true)]);
        assert_eq!(
            (open["done"].clone(), open["at"].clone()),
            (json!(true), Value::Null)
        );
    }

    fn agent_in(agent: Value, moves: bool) -> Value {
        kernel_flow("agent", &unlocked(), &agent, moves)
    }

    #[test]
    fn the_agent_flow_connects_then_restarts_and_is_done_at_its_first_request() {
        let none = json!({ "first_at": null, "bridge": "/b", "platforms": [{ "id": "a", "current": false }] });
        let unconnected = agent_in(none.clone(), false);
        assert_eq!(
            kinds(&unconnected),
            [("connect", "do", false), ("restart", "do", false)]
        );
        assert_eq!(unconnected["steps"][0]["title"], "Connect your agent app");
        assert_eq!(unconnected["steps"][1]["title"], "Start a new session");
        assert!(
            unconnected["steps"]
                .as_array()
                .unwrap()
                .iter()
                .all(|s| s["yours"] == false)
        );
        assert_eq!(unconnected["at"], stands("connect", None));
        // No `taji-register` at all is no platform current.
        let unlisted = json!({ "first_at": null, "platforms": null });
        assert_eq!(agent_in(unlisted, false)["at"]["step"], "connect");
        // While the binary must move to Applications, that comes first.
        let unmoved = json!({ "first_at": null, "platforms": [] });
        assert_eq!(
            agent_in(unmoved, true)["at"],
            stands(
                "connect",
                Some((
                    "move_first",
                    "drag Taji to Applications, then open it from there"
                ))
            )
        );

        let mut current = none;
        current["platforms"][0]["current"] = json!(true);
        let connected = agent_in(current.clone(), false);
        assert_eq!(connected["at"]["step"], "restart");
        assert_eq!(
            kinds(&connected),
            [("connect", "do", true), ("restart", "do", false)]
        );
        // Once a platform runs the bridge the move no longer stands in the way.
        let bridged = json!({ "first_at": null, "platforms": [{ "current": true }] });
        assert_eq!(agent_in(bridged, true)["at"], stands("restart", None));

        current["first_at"] = json!("2026-11-18T12:00:00Z");
        let done = agent_in(current, false);
        assert_eq!(
            (done["done"].clone(), done["at"].clone()),
            (json!(true), Value::Null)
        );
        assert_eq!(
            kinds(&done),
            [("connect", "do", true), ("restart", "do", true)]
        );
    }

    const SCAN: &str = r#"steps = [
  { id = "scan", yours = true, title = "Scan", say = "Scan the code." },
  { id = "other", title = "Other", say = "Do it." },
]
fields = [{ name = "phone", label = "Your number", kind = "text", on = "scan", help = "Country code first." }]
"#;

    #[test]
    fn a_step_serves_the_fields_asked_on_it_and_they_are_no_type_no_vault_no_brief() {
        let form = channel("wa", decl("wa", "start", SCAN));
        let mut link = unlocked();
        link["vault"]["state"] = json!("locked");
        let flow = of(&form, &link, "unlinked", (None, None));
        assert_eq!(
            flow["steps"][0]["fields"],
            json!([{ "name": "phone", "label": "Your number", "help": "Country code first." }])
        );
        assert_eq!(flow["steps"][1]["fields"], json!([]));
        // Only an `on` field: no `type` step, no `vault`, nothing in `brief`.
        assert_eq!(
            kinds(&flow),
            [("scan", "do", false), ("other", "do", false)]
        );
        assert_eq!(flow["brief"]["fields"], json!([]));
        assert!(flow["at"].is_null());
        // Beside a typed secret the field is still not the `type` step's.
        let beside = SCAN.replace(
            "fields = [",
            "fields = [{ name = \"token\", label = \"Token\", kind = \"secret\" }, ",
        );
        let flow = of(
            &channel("wa", decl("wa", "start", &beside)),
            &unlocked(),
            "unlinked",
            (None, None),
        );
        assert_eq!(flow["brief"]["fields"].as_array().map(Vec::len), Some(1));
        assert_eq!(flow["brief"]["fields"][0]["name"], "token");
        assert_eq!(flow["steps"][0]["fields"][0]["name"], "phone");
    }

    #[test]
    fn a_hand_is_served_until_the_flow_is_done() {
        let form = linked(decl("hi", "fields", KEY), None);
        let handed = hand_of(HandState::Working, None);
        let served = to_wire(Hand {
            flow: Some("hi".into()),
            ..handed.clone()
        });
        let of_hand = |link: &Value| {
            to_wire(flow(
                &form,
                &Facts {
                    link,
                    channels: &json!([]),
                    voice: &json!([]),
                    standing: &|_| None,
                    remote: None,
                    carried: &|_| Vec::new(),
                    mark: &|_| None,
                    can: &|_| None,
                    hand: &|id| (id == "hi").then(|| (handed.clone(), false)),
                    agent: &Value::Null,
                    moves: false,
                },
            ))
        };
        let mut link = unlocked();
        assert_eq!(of_hand(&link)["hand"], served);
        link["data"] = json!({ "hi": { "method": "key" } });
        assert_eq!(of_hand(&link)["hand"], Value::Null);
        assert_eq!(vault_in("unsealed")["hand"], Value::Null);
        assert_eq!(
            agent_in(json!({ "first_at": null, "platforms": [] }), false)["hand"],
            Value::Null
        );
    }

    #[test]
    fn a_flows_hand_names_the_flow_and_says_needs_you_where_the_user_stands() {
        let form = linked(decl("rv", "fields", REVIEW), None);
        let of_hand = |marked: bool, state: HandState, why: Option<&str>, need: bool| {
            let mark = marked.then(|| ("developer".to_string(), failed_at()));
            let served = hand_of(state, why);
            let hand = to_wire(flow(
                &form,
                &Facts {
                    link: &unlocked(),
                    channels: &json!([]),
                    voice: &json!([]),
                    standing: &|_| None,
                    remote: None,
                    carried: &|_| Vec::new(),
                    mark: &move |_| mark.clone(),
                    can: &|_| None,
                    hand: &|_| Some((served.clone(), need)),
                    agent: &Value::Null,
                    moves: false,
                },
            ))["hand"]
                .clone();
            assert_eq!(
                (&hand["session"], &hand["flow"]),
                (&json!("s"), &json!("rv"))
            );
            (hand["state"].clone(), hand["why"].clone())
        };
        let said = |state: &str, why: Value| (json!(state), why);
        // Unmarked it stands on `developer`, the user's; marked, on `app`, the agent's.
        for state in [HandState::Asking, HandState::Failed, HandState::Stopped] {
            let word = to_wire(state);
            assert_eq!(
                of_hand(false, state, Some("Its own."), true),
                (word.clone(), json!("Its own.")),
                "{word}"
            );
        }
        assert_eq!(
            of_hand(true, HandState::Working, None, false),
            said("working", Value::Null)
        );
        assert_eq!(
            of_hand(true, HandState::Working, None, true),
            said("needs_you", json!("App"))
        );
        assert_eq!(
            of_hand(false, HandState::Working, None, false),
            said("needs_you", json!("Register"))
        );
        assert_eq!(
            of_hand(false, HandState::NeedsYou, Some("Which account?"), false),
            said("needs_you", json!("Which account?"))
        );
        assert_eq!(
            of_hand(true, HandState::Done, None, false),
            said("needs_you", json!("App"))
        );
    }

    fn first_of(forms: &[Form], link: &Value, state: &str) -> Value {
        let rows = json!([{ "id": "bot", "state": state }]);
        to_wire(first(
            forms,
            &Facts {
                link,
                channels: &rows,
                voice: &json!([]),
                standing: &|_| None,
                remote: None,
                carried: &|_| Vec::new(),
                mark: &|_| None,
                can: &|_| None,
                hand: &|id| (id == "first").then(|| (hand_of(HandState::Asking, None), false)),
                agent: &Value::Null,
                moves: false,
            },
        ))
    }

    #[test]
    fn the_first_flow_has_no_steps_and_a_prompt_until_a_provider_links_and_a_channel_leaves_it() {
        let served = kernel_flow("first", &unlocked(), &Value::Null, false);
        let keys = ["title", "form", "plugin", "steps", "carried", "at", "done"];
        let picked: Map<String, Value> = (keys.iter())
            .map(|k| ((*k).into(), served[k].clone()))
            .collect();
        assert_eq!(
            Value::Object(picked),
            json!({
                "title": "Link your first provider", "form": "first", "plugin": null,
                "steps": [], "carried": [], "at": null, "done": false,
            })
        );
        let prompt = served["prompt"].as_str().expect("a prompt");
        assert!(prompt.contains("flow/pass") && prompt.len() <= 500);

        let forms = [
            channel("bot", decl("bot", "fields", PAIRING)),
            linked(decl("hi", "fields", KEY), None),
        ];
        let mut link = unlocked();
        let open = first_of(&forms, &link, "unlinked");
        assert_eq!(open["done"], false);
        assert!(open["prompt"].is_string());
        assert_eq!(open["hand"]["state"], "asking");
        // A linked channel is no provider.
        let channeled = first_of(&forms, &link, "linked");
        assert_eq!(channeled["done"], false);
        assert!(channeled["prompt"].is_string());
        link["data"] = json!({ "hi": { "method": "key" } });
        let done = first_of(&forms, &link, "unlinked");
        assert_eq!(done["done"], true);
        assert_eq!(
            (done["prompt"].clone(), done["hand"].clone()),
            (Value::Null, Value::Null)
        );
    }

    const TS_AUTH: &str = "https://login.tailscale.com/a/3f9c2b17e40d5a";
    const TS_FUNNEL: &str = "https://login.tailscale.com/f/funnel?node=nT7kq2CNTRL";
    const TS_HOST: &str = "taji.tail-test.ts.net";

    /// Remote Control's flow off Tailscale's real manifest, `GET /read/remote` reading `node`.
    fn remote_flow(node: Value, said: Option<&str>, paired: bool) -> Value {
        let manifest = Manifest::parse(include_str!(
            "../../../../../plugins/tailscale/taji-plugin.toml"
        ));
        let form = Form {
            plugin: "tailscale".into(),
            decl: manifest.link.into_iter().next().expect("a form"),
            post: Some(Post {
                route: "remote/link".into(),
                body: PostBody::default(),
            }),
            again: None,
            record: None,
            opens: Vec::new(),
            hosts: Vec::new(),
        };
        let mut full = json!({
            "state": "unset", "via": "Tailscale", "error": null, "host": null, "owner": null,
            "expires_utc": null, "open": null, "devices": [],
        });
        full.as_object_mut()
            .unwrap()
            .extend(node.as_object().unwrap().clone());
        let remote = RemoteStanding {
            node: full,
            said: said.map(str::to_string),
            paired,
        };
        to_wire(flow(
            &form,
            &Facts {
                link: &unlocked(),
                channels: &json!([]),
                voice: &json!([]),
                standing: &|_| None,
                remote: Some(&remote),
                carried: &|_| Vec::new(),
                mark: &|_| None,
                can: &|_| None,
                hand: &|_| None,
                agent: &Value::Null,
                moves: false,
            },
        ))
    }

    fn iphone() -> Value {
        json!([{ "id": "dev_1", "name": "iPhone", "paired_utc": 1, "seen_utc": 1, "synced": true }])
    }

    #[test]
    fn the_remote_flow_stands_off_read_remote() {
        let unset = remote_flow(json!({}), None, false);
        assert_eq!(
            kinds(&unset),
            [
                ("account", "do", false),
                ("public", "do", false),
                ("address", "do", false),
                ("pair", "pair", false)
            ]
        );
        assert_eq!(
            (unset["done"].clone(), unset["at"].clone()),
            (json!(false), Value::Null)
        );
        assert!(
            unset["steps"]
                .as_array()
                .unwrap()
                .iter()
                .all(|s| s["open"].is_null())
        );
        assert_eq!(unset["steps"][3]["title"], "Pair your phone");
        assert_eq!(
            unset["after_open"],
            json!({ "to": "https://login.tailscale.com/admin/machines", "label": "Turn off key expiry" })
        );
        assert!(unset["prompt"].is_string());

        let account = remote_flow(
            json!({ "state": "linking", "open": TS_AUTH }),
            Some("account"),
            false,
        );
        assert_eq!(account["at"]["step"], "account");
        assert_eq!(
            account["steps"][0]["open"],
            json!({ "to": TS_AUTH, "label": "Sign in" })
        );
        assert!(account["steps"][1]["open"].is_null());
        assert_eq!(
            kinds(&account),
            [
                ("account", "do", false),
                ("public", "do", false),
                ("address", "do", false),
                ("pair", "pair", false)
            ]
        );

        let public = remote_flow(
            json!({ "state": "linking", "open": TS_FUNNEL }),
            Some("public"),
            false,
        );
        assert_eq!(public["at"]["step"], "public");
        assert_eq!(
            public["steps"][1]["open"],
            json!({ "to": TS_FUNNEL, "label": "Open login.tailscale.com" })
        );
        assert!(public["steps"][0]["open"].is_null());
        assert_eq!(public["steps"][0]["done"], true);

        let resolving = remote_flow(json!({ "state": "linking" }), Some("address"), false);
        assert_eq!(resolving["at"]["step"], "address");
        assert_eq!(
            kinds(&resolving),
            [
                ("account", "do", true),
                ("public", "do", true),
                ("address", "do", false),
                ("pair", "pair", false)
            ]
        );

        let on = json!({ "state": "on", "host": TS_HOST });
        let pairing = remote_flow(on.clone(), Some("public"), false);
        assert_eq!(
            (pairing["done"].clone(), pairing["at"]["step"].clone()),
            (json!(false), json!("pair"))
        );
        assert_eq!(
            kinds(&pairing),
            [
                ("account", "do", true),
                ("public", "do", true),
                ("address", "do", true),
                ("pair", "pair", false)
            ]
        );
        assert_eq!(
            pairing["steps"][3]["say"],
            format!(
                "Point your phone's camera at the code, press Pair, then use Face ID.\nNo camera? Open {TS_HOST} on your phone and type the code."
            )
        );

        let mut paired_on = on.clone();
        paired_on["devices"] = iphone();
        let paired = remote_flow(paired_on.clone(), None, true);
        assert_eq!(
            (paired["done"].clone(), paired["at"].clone()),
            (json!(true), Value::Null)
        );
        assert!(kinds(&paired).iter().all(|(_, _, done)| *done));

        let again = remote_flow(paired_on, None, false);
        assert_eq!(again["done"], true);
        assert_eq!(
            again["at"]["step"], "pair",
            "a new code shows the QR to a second phone"
        );
        assert_eq!(again["steps"][3]["done"], false);

        let out = remote_flow(
            json!({ "state": "off", "error": "signed_out", "host": TS_HOST, "devices": iphone() }),
            None,
            false,
        );
        assert_eq!(out["done"], true);
        assert_eq!(
            (
                out["at"]["step"].clone(),
                out["at"]["word"].clone(),
                out["at"]["say"].clone()
            ),
            (
                json!("account"),
                json!("signed_out"),
                json!("Tailscale signed Taji out. Sign in again to reach Taji from your phone.")
            )
        );
    }
}
