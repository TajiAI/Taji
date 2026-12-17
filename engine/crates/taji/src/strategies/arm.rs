//! Arming: Taji's own act, never a plugin's. [`Lanes::sheet`] is the arm
//! form a person reads: the lines measured from the key's `proposal/` copy,
//! the plugin's words, their digest, every refusal an arm would meet now and
//! whether it takes the by-hand sheet token. [`Lanes::arm`] arms on that
//! digest alone, by [`ArmBy`]: `local`, the sheet, your phone inside its
//! by-hand window, your agent, or your approval of what your agent asked.
//! In this order: a by-hand row (a live account, or approvals on) not armed
//! by hand is `hand`; the form measured again
//! from the copy, the plugin as it is now and the account's row, any other
//! digest `consent`; the proposal weighed again (its caps `bounds`, a live
//! row's included); a by-hand row `live_closed` while this system's lane
//! gate has not passed ([`Told::live`]); a live row `live_grant` while its
//! plugin holds no live grant ([`super::live`]); then the copies moved to
//! `snapshot/`, their digests bound under the vault's MAC and named in its
//! index ([`registry::commit_by`]), which a copy not as measured refuses
//! `consent`, and a key held `approvals_on` or `live_grant` `hand` but by
//! hand, whose arm lifts both. Your agent's arm of a by-hand row, or of a
//! key it disarmed while you held it, is measured through each of these as
//! your approval's would be and arms nothing: where none refuses it, it is
//! [`Refused::Asks`], which the wire parks for your approval, and your
//! approval ([`ArmBy::Approved`]) measures it all again. The row comes into
//! force at the kernel's next load of the registry; a live one not before
//! the lane gate passes ([`super::Strategies::armed`]).

use serde_json::Value;
use taji_plugin::Refusal;
use taji_trading::Account;
use taji_trading::strategy::Holder;

use super::lane::{Form, Lanes, Told, measure, weigh};
use super::lines::{self, Proposal};
use super::registry::{self, ArmBy, Key, Row, Runner, Side};

/// Why an arm or its form was refused, in the wire's words.
#[derive(Debug)]
pub enum Refused {
    /// 400 `bad_ask`: no key.
    BadAsk(String),
    /// 403 `hand`: a by-hand row without the by-hand sheet token.
    Hand(String),
    /// 404 `proposal`.
    Proposal(String),
    /// 404 `not_found`: no row under the key.
    NotFound(String),
    /// 404 `desk`.
    Desk(String),
    /// 404 `account`.
    Account(String),
    /// 409 `consent`: the form as measured now.
    Consent(Form),
    /// 409 `not_running`: the plugin is not running.
    NotRunning(String),
    /// 409 `parked`: no trading root is seated.
    Parked(String),
    /// 409 `journal`: what the key left would not read.
    Journal(String),
    /// 409 `bounds`: 2b's words on its caps.
    Bounds(String),
    /// 409 `refused`: every other reason, `(error, reason)`.
    Unarmable(Vec<(String, String)>),
    /// 409 `live_closed`.
    LiveClosed(String),
    /// 409 `live_grant`: a live row whose plugin holds no live grant.
    LiveGrant(String),
    /// 409 `not_installed`: no plugin installed from the registry runs under the id.
    NotInstalled(String),
    /// 409 `consent`: a live grant's form as it reads now.
    LiveConsent { lines: Vec<String>, digest: String },
    /// The registry's: `locked`, `unsealed`, `full`, `vault`, `disk`.
    Registry(registry::Refused),
    /// 409 `consent`: what your approval was asked over changed since: the
    /// row armed again, a hold or condition on it, or your hold's reason
    /// under its key.
    Changed(String),
    /// Your agent's arm or resume that your approval alone lets through,
    /// every other refusal it could meet passed: the wire parks it.
    Asks(Box<Asking>),
}

/// Your agent's arm or resume of a key that only your approval lets
/// through: what the wire parks for you ([`crate::wire::strategies`]).
#[derive(Debug)]
pub struct Asking {
    pub key: Key,
    /// Its account's handle.
    pub account: String,
    pub why: AskWhy,
    /// What the approval card draws: the whole arm form, or the resumed row
    /// as the list reads it.
    pub preview: Value,
    /// What your approval sends: the arm's `digest` and [`ArmOver`], or the
    /// resume's [`super::ResumeOver`]; the approval reads back the public
    /// `{digest}` or `{}` alone.
    pub body: Value,
    /// What it puts at stake, as the strategy door words it.
    pub stakes: crate::trading::stakes::Stakes,
}

/// What else your approval of your agent's arm is asked over, beside its
/// form: your hold's reason your agent's disarm kept under the key, and
/// whether you hold the row armed under it. Either moved since is
/// [`Refused::Changed`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArmOver {
    pub halted: Option<String>,
    pub yours: bool,
}

/// Why your agent's ask is yours to approve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AskWhy {
    /// Its account is live.
    Live,
    /// Its account's approvals are on.
    Approvals,
    /// You hold the row, or held it when your agent disarmed it.
    Yours,
}

/// A proposal's arm form as the sheet draws it.
#[derive(Debug, Clone)]
pub struct Sheet {
    pub form: Form,
    /// Whether arming it takes the by-hand sheet token.
    pub by_hand: bool,
    /// `(error, reason)`: what an arm would meet now, in its order.
    pub refusals: Vec<(String, String)>,
}

/// A row armed: its key, and the digest it was armed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Armed {
    pub key: String,
    pub digest: String,
}

/// What [`Lanes::arm`] read before it measured.
struct Read {
    told: Told,
    key: Key,
    proposal: Proposal,
    by_hand: bool,
}

impl Lanes {
    /// The arm form of `plugin`'s proposal `name` on `desk`.
    ///
    /// # Errors
    /// What measuring its form met.
    pub async fn sheet(&self, desk: &str, plugin: &str, name: &str) -> Result<Sheet, Refused> {
        let form = self.form(desk, plugin, name).await.map_err(met)?;
        let read = self.read(desk, plugin, name)?;
        let refusals = match weighed(&read.told, plugin, &read.proposal) {
            Ok(refusals) => refusals,
            Err(r) => vec![(r.error, r.reason)],
        };
        Ok(Sheet {
            form,
            by_hand: read.by_hand,
            refusals,
        })
    }

    /// `plugin`'s proposal `name` on `desk` armed on the form of `digest` by
    /// `by`. Your agent's arm of a by-hand row, or of a key it disarmed
    /// while you held it, is measured as your approval's would be and, where
    /// nothing else refuses it, is [`Refused::Asks`]: it arms nothing.
    ///
    /// # Errors
    /// [`Refused`], in the order the module names.
    pub async fn arm(
        &self,
        (desk, plugin, name): (&str, &str, &str),
        digest: &str,
        by: ArmBy,
        over: Option<ArmOver>,
    ) -> Result<Armed, Refused> {
        let Read {
            told,
            key,
            proposal,
            by_hand,
        } = self.read(desk, plugin, name)?;
        let agent = by == ArmBy::Agent;
        // Your agent's ask is measured as your approval would arm it.
        let measured = if agent { ArmBy::Approved } else { by };
        if by_hand && !measured.is_hand() {
            return Err(by_hand_only(&proposal.account));
        }
        let dir = key.dir(&told.state_dir);
        let (program, params) = registry::proposed_digests(&dir)
            .map_err(|_| Refused::Proposal(format!("{} has no proposal", key.seat())))?;
        let program = match proposal.runner {
            Runner::Child => Some(program.ok_or_else(|| {
                Refused::Unarmable(vec![("proposal".into(), "its program copy is gone".into())])
            })?),
            Runner::Process => None,
        };
        let proposer = (told.plugin)(plugin)
            .ok_or_else(|| Refused::NotRunning(format!("{plugin} is not running")))?;
        let (root, held) = {
            let seated = self.seated();
            (seated.root.clone(), seated.rows.contains_key(&key.seat()))
        };
        let form = measure(
            &told,
            root,
            held,
            &key,
            &proposal,
            &proposer,
            program.as_deref(),
        )
        .await
        .map_err(met)?;
        if form.digest != digest {
            return Err(Refused::Consent(form));
        }
        // Your approval holds to what its card was asked over; a locked vault reads nothing, and the commit refuses it.
        if by == ArmBy::Approved
            && let Some(now) = self.arm_over(&told, &key)
            && over.as_ref() != Some(&now)
        {
            return Err(Refused::Changed(changed(&key)));
        }

        let mut bounds = Vec::new();
        let mut other = Vec::new();
        let (mut closed, mut ungranted) = (None, None);
        for (error, reason) in weighed(&told, plugin, &proposal).map_err(met)? {
            match error.as_str() {
                "live_closed" => closed = Some(reason),
                "live_grant" => ungranted = Some(reason),
                "bounds" => bounds.push(reason),
                _ => other.push((error, reason)),
            }
        }
        if !other.is_empty() {
            return Err(Refused::Unarmable(other));
        }
        if !bounds.is_empty() {
            return Err(Refused::Bounds(bounds.join("; ")));
        }
        if let Some(why) = closed {
            return Err(Refused::LiveClosed(why));
        }
        if let Some(why) = ungranted {
            return Err(Refused::LiveGrant(why));
        }

        // Read again just before signing: approvals turned on since are a by-hand row's.
        let account = account(&told, &proposal.account).ok_or_else(|| {
            Refused::Account(format!("no account {} is linked", proposal.account))
        })?;
        let by_hand = lines::by_hand(&account);
        if by_hand && !measured.is_hand() {
            return Err(by_hand_only(&account.id));
        }
        if by_hand {
            (told.live)().map_err(|why| Refused::LiveClosed(why.to_string()))?;
        }
        if side(&account) == Side::Live && super::live::granted(&told, &proposer).is_none() {
            return Err(Refused::LiveGrant(ungranted_words(plugin)));
        }
        let unarmable = |why: String| Refused::Unarmable(vec![("orders".into(), why)]);
        let row = Row {
            key: String::new(),
            desk: proposal.desk.clone(),
            plugin: plugin.into(),
            plugin_digest: proposer.digest,
            plugin_version: proposer.version,
            name: proposal.name.clone(),
            account: account.id.clone(),
            side: side(&account),
            by_hand: by.is_hand() && by_hand,
            runner: proposal.runner,
            gate: proposal.gate().map_err(Refused::Bounds)?,
            capital_usd: proposal.capital_usd,
            reads: proposal.reads.clone(),
            orders: proposal.declared().map_err(unarmable)?,
            program_digest: program,
            params_digest: params,
            armed_at: taji_types::clock::now(),
            mac: String::new(),
        };
        let vault = (told.vault)();
        let halted = agent
            && matches!(
                registry::admits(&told.state_dir, vault.as_deref(), &row, by),
                Err(registry::Refused::Halted(_))
            );
        if agent && (by_hand || halted) {
            return match registry::admits(&told.state_dir, vault.as_deref(), &row, measured) {
                Ok(()) => Err(Refused::Asks(Box::new(Asking {
                    stakes: crate::wire::strategies::stakes(true, &key, row.side, &row.gate),
                    why: asked_why(&account, by_hand),
                    account: account.id,
                    preview: crate::wire::strategies::form_preview(Sheet {
                        form: form.clone(),
                        by_hand,
                        refusals: Vec::new(),
                    }),
                    body: serde_json::json!({
                        "digest": form.digest,
                        "over": self.arm_over(&told, &key),
                    }),
                    key,
                }))),
                Err(registry::Refused::Consent) => Err(self
                    .form(desk, plugin, name)
                    .await
                    .map_or_else(met, Refused::Consent)),
                Err(e) => Err(Refused::Registry(e)),
            };
        }
        match registry::commit_by(&told.state_dir, vault.as_deref(), row, by) {
            Ok(_) => Ok(Armed {
                key: key.source(),
                digest: form.digest,
            }),
            // Proposed again between the measure and the move: the form as it is now.
            Err(registry::Refused::Consent) => Err(self
                .form(desk, plugin, name)
                .await
                .map_or_else(met, Refused::Consent)),
            Err(e) => Err(Refused::Registry(e)),
        }
    }

    /// [`ArmOver`] as `key` stands now; `None` without the open vault.
    fn arm_over(&self, told: &Told, key: &Key) -> Option<ArmOver> {
        let vault = (told.vault)().filter(|vault| !vault.is_locked())?;
        let index = registry::Index::read(&vault).ok()?;
        let source = key.source();
        let on_root = (self.seated().root.clone())
            .is_some_and(|root| root.held(&key.seat()).contains_key(&Holder::Person));
        let yours = (index.rows.get(&source))
            .is_some_and(|entry| on_root || entry.holds.contains_key(&Holder::Person));
        Some(ArmOver {
            halted: index.halted.get(&source).cloned(),
            yours,
        })
    }

    /// What the kernel told the lanes, the key, its proposal and whether its
    /// account arms by hand.
    fn read(&self, desk: &str, plugin: &str, name: &str) -> Result<Read, Refused> {
        let key = Key::new(desk, plugin, name)
            .map_err(|_| Refused::BadAsk(format!("{desk}/{plugin}/{name} is no strategy's key")))?;
        let told = (self.seated().told.clone())
            .ok_or_else(|| Refused::Proposal("this Taji takes no proposal yet".into()))?;
        let proposal = Proposal::read(&key.dir(&told.state_dir))
            .ok_or_else(|| Refused::Proposal(format!("{} has no proposal", key.seat())))?;
        let by_hand = account(&told, &proposal.account).is_some_and(|a| lines::by_hand(&a));
        Ok(Read {
            told,
            key,
            proposal,
            by_hand,
        })
    }
}

/// `proposal` weighed again as the arm meets it: its program is the
/// kernel's copy now, so where the plugin's own file stands is no refusal.
fn weighed(
    told: &Told,
    plugin: &str,
    proposal: &Proposal,
) -> Result<Vec<(String, String)>, Refusal> {
    let body: Value = serde_json::to_value(proposal)
        .map_err(|e| Refusal::new(409, "proposal", format!("its proposal: {e}")))?;
    Ok((weigh(told, plugin, body)?.refusals.into_iter())
        .filter(|(error, _)| *error != "program")
        .map(|(error, reason)| (error.to_string(), reason))
        .collect())
}

fn account(told: &Told, handle: &str) -> Option<Account> {
    (told.accounts)().into_iter().find(|a| a.id == handle)
}

/// Why a live row of `plugin`, which holds no live grant, is not armed.
pub(super) fn ungranted_words(plugin: &str) -> String {
    format!("{plugin} is not opted in to trade live: opt it in by hand in Taji's own window")
}

/// Why your agent's ask of a row on `account` is yours: its account, where
/// the row is `by_hand`, else your hold.
pub(super) fn asked_why(account: &Account, by_hand: bool) -> AskWhy {
    match (by_hand, side(account)) {
        (false, _) => AskWhy::Yours,
        (true, Side::Live) => AskWhy::Live,
        (true, _) => AskWhy::Approvals,
    }
}

/// Why your approval of `key` arms or resumes nothing: what it was asked over moved.
pub(super) fn changed(key: &Key) -> String {
    format!(
        "{} changed since your agent asked: its hold, condition or row is not what you were shown",
        key.seat()
    )
}

fn by_hand_only(handle: &str) -> Refused {
    Refused::Hand(format!(
        "{handle} is live or its approvals are on: arm it by hand in Taji's own window"
    ))
}

fn side(account: &Account) -> Side {
    match taji_trading::strategy::Side::of(account.arm()) {
        taji_trading::strategy::Side::Paper => Side::Paper,
        taji_trading::strategy::Side::Sim => Side::Sim,
        taji_trading::strategy::Side::Live => Side::Live,
    }
}

/// A measure's refusal in the arm's words.
fn met(r: Refusal) -> Refused {
    match (r.status, r.error.as_str()) {
        (_, "bad_ask") => Refused::BadAsk(r.reason),
        (404, "proposal") => Refused::Proposal(r.reason),
        (_, "desk") => Refused::Desk(r.reason),
        (_, "account") => Refused::Account(r.reason),
        (_, "plugin") => Refused::NotRunning(r.reason),
        (_, "parked") => Refused::Parked(r.reason),
        (_, "journal") => Refused::Journal(r.reason),
        (_, "bounds") => Refused::Bounds(r.reason),
        _ => Refused::Unarmable(vec![(r.error, r.reason)]),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::net::SocketAddr;
    use std::sync::mpsc::{Receiver, Sender, SyncSender};
    use std::sync::{Arc, Mutex, PoisonError};

    use serde_json::{Value, json};
    use taji_brokerage::{InstrumentClass, OrderWord};
    use taji_plugin::{OrdersDecl, Runs};
    use taji_secrets::{SecretBytes, UnlockedVault, VaultHandle};
    use taji_trading::Account;

    use crate::strategies::lane::{Lane, Lanes, Told};
    use crate::strategies::lines::Proposer;
    use crate::strategies::registry::{self, KernelWhy, Key, Plugin};
    use crate::strategies::{Answered, Strategies, answered};
    use crate::trading::automated::{Desk, plugin};
    use crate::trading::{TradingState, Wake};
    use crate::wire::tests::{AGENT, HAND, HAND_SHEET, TOKEN, get_as, post_as};
    use crate::wire::{AppVerb, Reply, WireCtx};

    /// A change made to each account row the kernel reads.
    pub(crate) type Mark = fn(&mut Account);

    /// What the kernel holds now, which a test moves: echo as it runs, the
    /// marks on the accounts, and the vault this run holds.
    pub(crate) struct Now {
        pub(crate) echo: Plugin,
        pub(crate) mark: Mark,
        pub(crate) vault: Option<Arc<UnlockedVault>>,
        /// What the lanes are told of this system's lane gate.
        pub(crate) lane: fn() -> Result<(), &'static str>,
    }

    /// What the wire hands the kernel's loop, the test's own thread here:
    /// a strategy verb to finish and answer, or a post's answer.
    pub(crate) enum Looped {
        Answered(Answered, SyncSender<Reply>),
        Posted(u16, String),
    }

    /// A sim account's state seated over its rows, the kernel's lanes told
    /// what it holds `now`, and a wire whose strategy verbs reach them,
    /// each finished on the test's thread as the kernel's loop finishes it.
    pub(crate) struct Bench {
        pub(crate) desk: Desk,
        pub(crate) state: TradingState,
        pub(crate) wakes: Receiver<Wake>,
        pub(crate) lanes: Lanes,
        pub(crate) now: Arc<Mutex<Now>>,
        pub(crate) addr: SocketAddr,
        events: Arc<crate::wire::events::Events>,
        looped: Receiver<Looped>,
        to_loop: Sender<Looped>,
        wire: Arc<crate::wire::Wire>,
        /// The phone's door, once [`Self::phone`] opened it.
        door: Option<Door>,
    }

    /// The phone's door beside the bench's wire, and the device tokens it
    /// minted: one inside its by-hand window, one past it.
    pub(crate) struct Door {
        at: SocketAddr,
        _open: crate::wire::Stop,
        pub(crate) fresh: String,
        pub(crate) stale: String,
    }

    impl Bench {
        pub(crate) fn new(mark: Mark) -> Self {
            Self::with(mark, |_| {})
        }

        /// [`Self::new`], its registry made ready by `ready` before it is seated.
        pub(crate) fn with(mark: Mark, ready: impl FnOnce(&mut Strategies)) -> Self {
            let desk = Desk::new();
            let now = Arc::new(Mutex::new(Now {
                echo: plugin(),
                mark,
                vault: Some(opened(&desk)),
                lane: taji_host::lane::live,
            }));
            let held = now.clone();
            let mut strategies = Strategies::over(
                desk.path(),
                Some(&desk.vault),
                Arc::new(move |id| (id == "echo").then(|| lock(&held).echo.clone())),
            );
            ready(&mut strategies);
            let lanes = strategies.lanes().clone();
            let (mut state, wakes) = desk.seated(strategies);
            let events = crate::wire::events::Events::new(crate::wire::ws::Stamper::booted());
            state.hear_holds(events.clone());
            program(&desk, "#!/bin/sh\necho buy\n");
            told(&desk, &lanes, &now);
            let (to_loop, looped) = std::sync::mpsc::channel();
            let (addr, wire) = wired(&lanes, desk.tokio(), to_loop.clone());
            Self {
                desk,
                state,
                wakes,
                lanes,
                now,
                addr,
                events,
                looped,
                to_loop,
                wire,
                door: None,
            }
        }

        /// The phone's door opened on this bench's wire, two phones paired
        /// over it: one whose token is past its 300 s by-hand window, one
        /// paired after, inside it.
        pub(crate) fn phone(&mut self) -> (String, String) {
            use crate::wire::remote::Remote;
            use crate::wire::tests::remote::pair_on;
            use webauthn_authenticator_rs::softpasskey::SoftPasskey;
            if self.door.is_none() {
                let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
                let at = listener.local_addr().expect("its address");
                let host = crate::wire::remote::tests::HOST;
                let user = taji_types::ids::mint("user");
                let remote = Arc::new(Mutex::new(
                    Remote::new(host, "Mac", user).expect("a remote"),
                ));
                let open = self.wire.start_remote(listener, host, remote.clone());
                let code = |remote: &Mutex<Remote>| {
                    remote
                        .lock()
                        .expect("held")
                        .mint(taji_types::clock::now().as_second())
                };
                let stale = pair_on(at, &code(&remote), &mut SoftPasskey::new(true)).token;
                remote.lock().expect("held").age(301);
                let fresh = pair_on(at, &code(&remote), &mut SoftPasskey::new(true)).token;
                self.door = Some(Door {
                    at,
                    _open: open,
                    fresh,
                    stale,
                });
            }
            let door = self.door.as_ref().expect("opened");
            (door.fresh.clone(), door.stale.clone())
        }

        /// `body` posted to `path` on the phone's door with device `token`,
        /// finished as [`Self::post`] finishes it.
        pub(crate) fn post_phone(&mut self, token: &str, path: &str, body: &str) -> (u16, String) {
            let at = self.door.as_ref().expect("the phone's door").at;
            let (token, path, body) = (token.to_owned(), path.to_owned(), body.to_owned());
            self.finish(move || {
                crate::wire::tests::remote::ask(at, "POST", &path, Some(&token), &body)
            })
        }

        /// `body` posted to `path` on `token`, each verb the wire hands the
        /// kernel's loop finished here, under the vault `now` holds, and its
        /// change put on the root before it answers.
        pub(crate) fn post(&mut self, token: &str, path: &str, body: &str) -> (u16, String) {
            let addr = self.addr;
            let (token, path, body) = (token.to_owned(), path.to_owned(), body.to_owned());
            self.finish(move || post_as(addr, &token, &path, &body))
        }

        /// What `send` posts, each verb the wire hands the loop finished here.
        fn finish(
            &mut self,
            send: impl FnOnce() -> (u16, String) + Send + 'static,
        ) -> (u16, String) {
            let tx = self.to_loop.clone();
            let poster = std::thread::spawn(move || {
                let (status, answer) = send();
                let _ = tx.send(Looped::Posted(status, answer));
            });
            loop {
                match (self.looped.recv_timeout(taji_types::testing::HANG)).expect("an answer") {
                    Looped::Answered(asked, answer) => {
                        let vault = lock(&self.now).vault.clone();
                        let (reply, applied) =
                            self.state
                                .answered(vault.as_deref(), asked, self.desk.tokio());
                        if let Some(applied) = applied {
                            self.desk.rt.block_on(applied);
                        }
                        let _ = answer.send(reply);
                    }
                    Looped::Posted(status, answer) => {
                        poster.join().expect("posted");
                        return (status, answer);
                    }
                }
            }
        }

        /// `verb` of `name` posted with `body` by `token`: its status and answer.
        pub(crate) fn act(
            &mut self,
            token: &str,
            name: &str,
            verb: &str,
            body: Value,
        ) -> (u16, Value) {
            let path = format!("/verb/strategies/desk/echo/{name}/{verb}");
            let (status, answer) = self.post(token, &path, &body.to_string());
            (status, serde_json::from_str(&answer).expect("JSON"))
        }

        /// [`Self::act`] with no body, its status and `error` where it refused.
        pub(crate) fn asked(&mut self, token: &str, name: &str, verb: &str) -> (u16, Value) {
            match self.act(token, name, verb, json!({})) {
                (200, answer) => (200, answer),
                (status, answer) => (status, answer["error"].clone()),
            }
        }

        /// `name` proposed by echo, run by `runner`, its words `says`.
        pub(crate) fn propose(&self, name: &str, runner: &str, says: &str) -> Value {
            self.propose_body(proposal(&self.desk, name, runner, says))
        }

        pub(crate) fn propose_body(&self, body: Value) -> Value {
            let asked = self
                .lanes
                .ask(&Lane::Plugin("echo".into()), "propose", body);
            self.desk.rt.block_on(asked).expect("proposed")
        }

        /// `name`'s arm form, read on `token`.
        pub(crate) fn form(&self, token: &str, name: &str) -> (u16, Value) {
            let (status, body) = get_as(self.addr, token, &path("read", name));
            (status, serde_json::from_str(&body).expect("JSON"))
        }

        /// The digest `name`'s arm form shows the local token.
        pub(crate) fn digest(&self, name: &str) -> String {
            let (status, form) = self.form(TOKEN, name);
            assert_eq!(status, 200, "{form}");
            form["digest"].as_str().expect("a digest").into()
        }

        /// `name` armed on `digest` by `token`: its status and `error`, or
        /// its answer where it is 200.
        pub(crate) fn arm(&mut self, token: &str, name: &str, digest: &str) -> (u16, Value) {
            match self.act(token, name, "arm", json!({ "digest": digest })) {
                (200, answer) => (200, answer),
                (status, answer) => (status, answer["error"].clone()),
            }
        }

        /// The registry loaded again, as the kernel's loop does once an arm answers.
        pub(crate) fn loaded(&mut self) {
            let applied = self
                .state
                .changed(Some(&self.desk.vault), self.desk.tokio());
            if let Some(applied) = applied {
                self.desk.rt.block_on(applied);
            }
        }

        pub(crate) fn in_force(&self, name: &str) -> bool {
            self.state.strategies().armed(&key(name).seat()).is_some()
        }

        pub(crate) fn conditions(&self, name: &str) -> Option<&'static str> {
            (self.state.strategies().kernel().into_iter())
                .find(|(seat, _)| *seat == key(name).seat())
                .and_then(|(_, words)| words)
        }

        pub(crate) fn moved(&self, change: impl FnOnce(&mut Now)) {
            change(&mut lock(&self.now));
        }

        /// The lanes told this system's lane gate passed, as no system's has
        /// yet: the by-hand paths open in this test alone.
        pub(crate) fn open_lane(&self) {
            lock(&self.now).lane = || Ok(());
            told(&self.desk, &self.lanes, &self.now);
        }

        /// The lanes told this system's lane gate again, closed as on every system.
        pub(crate) fn close_lane(&self) {
            lock(&self.now).lane = taji_host::lane::live;
            told(&self.desk, &self.lanes, &self.now);
        }
    }

    /// The events log's `strategy_held` rows.
    pub(crate) fn held_events(bench: &Bench) -> Vec<Value> {
        let log: Value = serde_json::from_slice(&bench.events.read(None).body).expect("the log");
        (log["rows"].as_array().into_iter().flatten())
            .filter(|row| row["kind"] == "strategy_held")
            .cloned()
            .collect()
    }

    fn lock(now: &Mutex<Now>) -> std::sync::MutexGuard<'_, Now> {
        now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_loop(to_loop: &Mutex<Sender<Looped>>) -> std::sync::MutexGuard<'_, Sender<Looped>> {
        to_loop.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn key(name: &str) -> Key {
        Key::new("desk", "echo", name).expect("a key")
    }

    fn path(under: &str, name: &str) -> String {
        format!("/{under}/strategies/desk/echo/{name}/arm")
    }

    pub(crate) fn opened(desk: &Desk) -> Arc<UnlockedVault> {
        let password = SecretBytes::from_slice(b"a throwaway test vault");
        let vault = VaultHandle::open(desk.path()).and_then(|handle| handle.unlock(&password));
        Arc::new(vault.expect("the desk's vault"))
    }

    /// echo's package program `code/bin/run`, as `text`.
    pub(crate) fn program(desk: &Desk, text: &str) {
        let bin = desk.path().join("package").join("echo").join("bin");
        std::fs::create_dir_all(&bin).expect("a package");
        std::fs::write(bin.join("run"), text).expect("a program");
    }

    /// What the kernel tells `lanes` of `desk`: echo as `now` holds it, its
    /// package beside the state; the desk `desk` named Morning; the sim row
    /// with `now`'s mark made to it.
    fn told(desk: &Desk, lanes: &Lanes, now: &Arc<Mutex<Now>>) {
        let package = desk.path().join("package").join("echo");
        let data = desk.path().join("plugins").join("echo").join("data");
        std::fs::create_dir_all(&data).expect("its data");
        let (state, echo, accounts, vault) = (
            desk.path().to_path_buf(),
            now.clone(),
            now.clone(),
            now.clone(),
        );
        let live = lock(now).lane;
        lanes.measure_by(Told {
            state_dir: state.clone(),
            plugin: Arc::new(move |id| {
                let echo = lock(&echo).echo.clone();
                (id == "echo").then(|| Proposer {
                    id: "echo".into(),
                    version: echo.version,
                    publisher: echo.publisher,
                    digest: echo.digest,
                    orders: Some(OrdersDecl {
                        classes: [InstrumentClass::Equity].into(),
                        kinds: [OrderWord::Limit, OrderWord::Market, OrderWord::Oco].into(),
                        reprice: true,
                        runs: [Runs::Child, Runs::Process].into(),
                    }),
                    reads: vec!["bars".into()],
                    hosts: Vec::new(),
                    code: package.clone(),
                    data: data.clone(),
                })
            }),
            desk: Arc::new(|id| (id == "desk").then(|| "Morning".to_string())),
            accounts: Arc::new(move || {
                let mut rows = taji_trading::accounts::read_all(&state);
                rows.iter_mut().for_each(lock(&accounts).mark);
                rows
            }),
            vault: Arc::new(move || lock(&vault).vault.clone()),
            live,
        });
    }

    /// A wire whose strategy verbs reach `lanes` through the kernel's own
    /// answer, as `crate::kernel`'s app does on `tokio`, each the kernel's
    /// loop finishes handed to `to_loop`.
    fn wired(
        lanes: &Lanes,
        tokio: &tokio::runtime::Handle,
        to_loop: Sender<Looped>,
    ) -> (SocketAddr, Arc<crate::wire::Wire>) {
        let (lanes, tokio) = (lanes.clone(), tokio.clone());
        let to_loop = Mutex::new(to_loop);
        let root = crate::wire::tests::app_root(None);
        let plugins = crate::plugin::Registry::default();
        let dir = tempfile::tempdir().expect("a dir");
        let installed = crate::install::Installed::idle(dir.path());
        let state = std::path::PathBuf::from("/nonexistent/taji-wire-tests");
        let agents = Arc::new(crate::wire::agents::Agents::boot(&state));
        crate::wire::tests::wire_with(
            state,
            agents,
            || false,
            move |request| {
                let _held = &dir;
                crate::wire::answer(
                    &root,
                    &None::<&crate::tree::Tree>,
                    &|_| None,
                    &request,
                    &mut WireCtx {
                        spawn: &|_| {},
                        chart: &mut |_| panic!("no chart verb"),
                        layout: &mut |_, _| panic!("no layout verb"),
                        app: &mut |verb| match verb {
                            AppVerb::Strategy(asked) => {
                                Err(match tokio.block_on(answered(&lanes, asked)) {
                                    Answered::Now(reply) => reply,
                                    asked => {
                                        let (answer, answered) = std::sync::mpsc::sync_channel(1);
                                        let sent = lock_loop(&to_loop)
                                            .send(Looped::Answered(asked, answer));
                                        sent.expect("the loop hears");
                                        answered.recv().expect("the loop answered")
                                    }
                                })
                            }
                            other => panic!("no {other:?}"),
                        },
                        plugins: &plugins,
                        installed: &installed,
                    },
                )
            },
            crate::wire::ws::Stamper::booted(),
            crate::wire::ws::Carried::default(),
            Arc::default(),
        )
    }

    /// `name`'s proposal on `desk`'s account, run by `runner`, buying SPY at
    /// a limit in regular hours, its program echo's own for a `child` row.
    pub(crate) fn proposal(desk: &Desk, name: &str, runner: &str, says: &str) -> Value {
        let mut body = json!({
            "desk": "desk", "name": name, "account": desk.account, "runner": runner,
            "params": {"qty": 1},
            "caps": {
                "notional_cap": "1000", "max_contracts": "1", "max_future_contracts": "1",
                "max_intents_per_minute": 30, "max_ref_price_age_ms": 60_000,
                "position_limits": {"SPY": "10"},
            },
            "hours": "rth",
            "expires": taji_types::clock::now() + jiff::SignedDuration::from_hours(24),
            "capital_usd": "500", "reads": ["bars"],
            "orders": {"classes": ["equity"], "kinds": ["limit"], "reprice": true},
            "says": says,
        });
        if runner == "child" {
            body["program"] = "code/bin/run".into();
        }
        body
    }

    pub(crate) fn as_is(_: &mut Account) {}

    /// The account a live venue's: the kernel reads it so, the sim beneath it untouched.
    pub(crate) fn live(account: &mut Account) {
        account.brokerage = taji_trading::Brokerage::of(taji_alpaca::venue());
        account.live = true;
    }

    /// A venue's paper account with its approvals on.
    pub(crate) fn paper_approvals_on(account: &mut Account) {
        account.brokerage = taji_trading::Brokerage::of(taji_alpaca::venue());
        account.live = false;
        account.approvals = Some(true);
    }

    pub(crate) fn armed_at(bench: &Bench, name: &str) -> bool {
        key(name).dir(bench.desk.path()).join("row.json").is_file()
    }

    fn proposed_at(bench: &Bench, name: &str) -> bool {
        (key(name).dir(bench.desk.path()))
            .join(registry::PROPOSAL)
            .is_dir()
    }

    #[test]
    fn local_arms_a_sim_row_on_an_approvals_off_account() {
        let mut bench = Bench::new(as_is);
        let proposed = bench.propose("buyer", "child", "Buys SPY.");
        let digest = bench.digest("buyer");
        assert_eq!(json!(digest), proposed["digest"]);
        let (status, answer) = bench.arm(TOKEN, "buyer", &digest);
        assert_eq!(
            (status, answer),
            (
                200,
                json!({"key": "seat:desk/echo/buyer", "state": "armed", "digest": digest})
            )
        );
        assert!(armed_at(&bench, "buyer") && !proposed_at(&bench, "buyer"));
        let index = registry::Index::read(&bench.desk.vault).expect("the index");
        assert!(index.rows.contains_key("seat:desk/echo/buyer"));
        bench.loaded();
        assert!(bench.in_force("buyer"));
        assert_eq!(bench.conditions("buyer"), None);
    }

    /// The sheet's own token arms a sim row too; its by-hand one is no other.
    #[test]
    fn the_sheet_token_arms_a_sim_row_on_an_approvals_off_account() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm("test-sheet", "buyer", &digest).0, 200);
    }

    #[test]
    fn a_live_arm_without_the_by_hand_token_is_403_hand() {
        let mut bench = Bench::new(live);
        bench.propose("buyer", "child", "");
        let (status, form) = bench.form(TOKEN, "buyer");
        assert_eq!((status, &form["by_hand"]), (200, &json!(true)));
        let digest = form["digest"].as_str().expect("a digest");
        for token in [TOKEN, "test-sheet"] {
            assert_eq!(
                bench.arm(token, "buyer", digest),
                (403, json!("hand")),
                "{token}"
            );
        }
        // The by-hand sheet token passes that check, and live arming is closed.
        assert_eq!(
            bench.arm(HAND_SHEET, "buyer", digest),
            (409, json!("live_closed"))
        );
        assert!(!armed_at(&bench, "buyer") && proposed_at(&bench, "buyer"));
    }

    #[test]
    fn a_local_arm_on_an_approvals_on_paper_account_is_403_hand() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(TOKEN, "buyer", &digest), (403, json!("hand")));
        assert_eq!(
            bench.arm(HAND_SHEET, "buyer", &digest),
            (409, json!("live_closed"))
        );
        assert!(!armed_at(&bench, "buyer"));
    }

    /// The window's sheet bought with the wire token, no window key, is the
    /// plain sheet token: it arms and resumes no by-hand row.
    #[test]
    fn a_sheet_token_bought_with_wire_token_cannot_arm_or_resume_a_by_hand_row() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "seller");
        // Its account turns out a paper one with approvals on: re-linked after the arm.
        bench.moved(|now| now.mark = paper_approvals_on);
        let dir = tempfile::tempdir().expect("a temp dir");
        std::fs::write(dir.path().join("index.html"), "<!doctype html>").expect("the page");
        let mut env = crate::wire::app::Env::hold();
        env.set("TAJI_UI_DIR", dir.path());
        let (status, sheet) = crate::wire::tests::post(bench.addr, "/verb/ui/sheet", "{}");
        assert_eq!(status, 200, "{sheet}");
        let sheet: Value = serde_json::from_str(&sheet).expect("JSON");
        let nonce = sheet["url"]
            .as_str()
            .expect("a url")
            .split_once("?n=")
            .expect("a nonce")
            .1;
        let exchange = format!(
            "POST /app/token HTTP/1.1\r\nHost: localhost\r\nx-taji-nonce: {nonce}\r\nContent-Length: 0\r\n\r\n"
        );
        let (status, exchanged) = crate::wire::tests::http(bench.addr, &exchange);
        assert_eq!(status, 200, "{exchanged}");
        let exchanged: Value = serde_json::from_str(&exchanged).expect("JSON");
        let bought = exchanged["token"].as_str().expect("a token");

        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(bought, "buyer", &digest), (403, json!("hand")));
        assert!(!armed_at(&bench, "buyer"));
        assert_eq!(
            bench.asked(bought, "seller", "resume"),
            (403, json!("hand"))
        );
    }

    /// Arms `name` on `local` and loads it in force.
    pub(crate) fn armed_locally(bench: &mut Bench, name: &str) {
        bench.propose(name, "child", "");
        let digest = bench.digest(name);
        assert_eq!(bench.arm(TOKEN, name, &digest).0, 200);
        bench.loaded();
        assert!(bench.in_force(name));
    }

    /// The sim account's approvals switched `on`, written and told to the
    /// registry under `vault`, as the kernel's switch does.
    pub(crate) fn switch(bench: &mut Bench, on: bool, vault: Option<&UnlockedVault>) {
        let path = bench.desk.path().to_path_buf();
        taji_trading::accounts::set_approvals(&path, vault, &bench.desk.account, on)
            .expect("switched");
        let applied = bench.state.approvals_switched(vault, bench.desk.tokio());
        if let Some(applied) = applied {
            bench.desk.rt.block_on(applied);
        }
    }

    /// Whether the vault's index holds `name` on `approvals_on`.
    fn signed_approvals_on(bench: &Bench, name: &str) -> bool {
        let index = registry::Index::read(&bench.desk.vault).expect("the index");
        (index.rows.get(&key(name).source()))
            .is_some_and(|entry| entry.kernel.contains(&KernelWhy::ApprovalsOn))
    }

    pub(crate) fn verified(strategies: &Strategies, name: &str) -> Option<registry::Verified> {
        (strategies.loaded.iter())
            .find(|l| l.key == key(name))
            .map(|l| l.verified.clone())
    }

    /// Turning approvals on holds every row of the account armed by `local`:
    /// a Kernel `approvals_on`, signed into the vault's index and told once.
    /// Turning them off, a reload and a restart lift nothing.
    #[test]
    fn turning_approvals_on_holds_the_accounts_local_armed_rows() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let vault = opened(&bench.desk);
        switch(&mut bench, true, Some(&vault));
        assert!(!bench.in_force("buyer"));
        let held = bench.conditions("buyer").expect("held");
        assert!(held.starts_with("approvals_on"), "{held}");
        let root = bench.state.root();
        let holder = taji_trading::strategy::Holder::Kernel;
        assert!(root.held(&key("buyer").seat()).contains_key(&holder));

        switch(&mut bench, false, Some(&vault));
        bench.loaded();
        assert!(
            !bench.in_force("buyer"),
            "turning approvals off lifts nothing"
        );
        let fenced = Some(registry::Verified::Held([KernelWhy::ApprovalsOn].into()));
        assert_eq!(verified(bench.state.strategies(), "buyer"), fenced);
        let now = bench.now.clone();
        let restarted = Strategies::over(
            bench.desk.path(),
            Some(&bench.desk.vault),
            Arc::new(move |id| (id == "echo").then(|| lock(&now).echo.clone())),
        );
        assert_eq!(
            verified(&restarted, "buyer"),
            fenced,
            "a restart lifts nothing"
        );
        assert!(signed_approvals_on(&bench, "buyer"));
        let told: Vec<Value> = held_events(&bench)
            .into_iter()
            .filter(|row| row["strategy"]["conditions"] == json!(["approvals_on"]))
            .collect();
        assert_eq!(told.len(), 1, "{told:?}");
    }

    /// A key held `approvals_on` arms again on the by-hand sheet token alone,
    /// whatever its account's approvals are now: `local` and the plain sheet
    /// arm nothing.
    #[test]
    fn a_local_re_arm_of_a_key_held_approvals_on_is_403_hand() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let vault = opened(&bench.desk);
        switch(&mut bench, true, Some(&vault));
        switch(&mut bench, false, Some(&vault));
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        for token in [TOKEN, "test-sheet"] {
            assert_eq!(
                bench.arm(token, "buyer", &digest),
                (403, json!("hand")),
                "{token}"
            );
        }
        assert!(proposed_at(&bench, "buyer"));
        bench.loaded();
        assert!(!bench.in_force("buyer"));
        assert!(signed_approvals_on(&bench, "buyer"));
    }

    #[test]
    fn a_by_hand_re_arm_lifts_approvals_on() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let vault = opened(&bench.desk);
        switch(&mut bench, true, Some(&vault));
        switch(&mut bench, false, Some(&vault));
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(HAND_SHEET, "buyer", &digest).0, 200);
        assert!(!signed_approvals_on(&bench, "buyer"));
        bench.loaded();
        assert!(bench.in_force("buyer"));
        assert_eq!(bench.conditions("buyer"), None);
    }

    /// Approvals turned on under a locked vault hold the row at once, and the
    /// unlock signs the hold.
    #[test]
    fn approvals_on_under_a_locked_vault_is_signed_at_unlock() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let locked = opened(&bench.desk);
        locked.lock();
        switch(&mut bench, true, Some(&locked));
        assert!(!bench.in_force("buyer"));
        assert!(!signed_approvals_on(&bench, "buyer"));
        let path = bench.desk.path().to_path_buf();
        let applied = bench
            .state
            .opened(&path, opened(&bench.desk), bench.desk.tokio());
        if let Some(applied) = applied {
            bench.desk.rt.block_on(applied);
        }
        assert!(signed_approvals_on(&bench, "buyer"));
        assert!(!bench.in_force("buyer"));
    }

    /// `resume` never lifts `approvals_on`: while the approvals are on it is
    /// a by-hand row's, and once they are off it lifts nothing it holds.
    #[test]
    fn resume_does_not_lift_approvals_on() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let vault = opened(&bench.desk);
        switch(&mut bench, true, Some(&vault));
        assert_eq!(bench.asked(TOKEN, "buyer", "resume"), (403, json!("hand")));
        switch(&mut bench, false, Some(&vault));
        let (status, resumed) = bench.asked(TOKEN, "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(resumed["lifted"], json!([]));
        assert_eq!(resumed["conditions"], json!(["approvals_on"]));
        assert_eq!(resumed["state"], "held");
        assert!(!bench.in_force("buyer"));
        assert!(signed_approvals_on(&bench, "buyer"));
    }

    #[test]
    fn a_live_row_without_caps_is_refused() {
        let mut bench = Bench::new(as_is);
        let mut uncapped = proposal(&bench.desk, "buyer", "child", "");
        uncapped["caps"]["notional_cap"] = "0".into();
        bench.propose_body(uncapped);
        // Its account turns out live: re-linked after the proposal.
        bench.moved(|now| now.mark = live);
        let (status, form) = bench.form(TOKEN, "buyer");
        assert_eq!(status, 200);
        let words: Vec<&str> = (form["refusals"].as_array().expect("refusals").iter())
            .map(|r| r["error"].as_str().expect("a word"))
            .collect();
        assert_eq!(words, ["live_closed", "live_grant", "bounds"]);
        let digest = form["digest"].as_str().expect("a digest");
        assert_eq!(bench.arm(TOKEN, "buyer", digest), (403, json!("hand")));
        let (status, answer) = bench.post(
            HAND_SHEET,
            &path("verb", "buyer"),
            &json!({ "digest": digest }).to_string(),
        );
        let answer: Value = serde_json::from_str(&answer).expect("JSON");
        assert_eq!((status, &answer["error"]), (409, &json!("bounds")));
        let reason = answer["reason"].as_str().expect("a reason");
        assert!(reason.contains("notional_cap must be > 0"), "{reason}");
        assert!(!armed_at(&bench, "buyer"));
    }

    #[test]
    fn an_arm_with_another_digest_is_409_consent() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "Buys SPY.");
        let (_, form) = bench.form(TOKEN, "buyer");
        let other = "0".repeat(64);
        let (status, answer) = bench.post(
            TOKEN,
            &path("verb", "buyer"),
            &json!({ "digest": other }).to_string(),
        );
        let answer: Value = serde_json::from_str(&answer).expect("JSON");
        assert_eq!((status, &answer["error"]), (409, &json!("consent")));
        for member in ["lines", "says", "digest"] {
            assert_eq!(answer[member], form[member], "{member}");
        }
        assert!(!armed_at(&bench, "buyer") && proposed_at(&bench, "buyer"));
        assert_eq!(bench.arm(TOKEN, "buyer", "").1, json!("consent"));
    }

    /// The plugin proposes another program after you read the form, or the
    /// kernel's copy is swapped under it: the form you read is not the one
    /// standing, so nothing arms.
    #[test]
    fn a_program_swapped_between_the_form_and_the_arm_is_409_consent() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "");
        let read = bench.digest("buyer");
        program(&bench.desk, "#!/bin/sh\necho sell\n");
        bench.propose("buyer", "child", "");
        assert_eq!(bench.arm(TOKEN, "buyer", &read), (409, json!("consent")));
        assert!(!armed_at(&bench, "buyer"));

        let read = bench.digest("buyer");
        let copy = key("buyer")
            .dir(bench.desk.path())
            .join(registry::PROPOSAL)
            .join(registry::PROGRAM);
        std::fs::write(&copy, "#!/bin/sh\necho swapped\n").expect("swapped");
        assert_eq!(bench.arm(TOKEN, "buyer", &read), (409, json!("consent")));
        assert!(!armed_at(&bench, "buyer"));
    }

    #[test]
    fn a_proposal_whose_plugin_was_updated_since_is_409_consent() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "");
        let read = bench.digest("buyer");
        bench.moved(|now| now.echo.version = "1.0.1".into());
        assert_eq!(bench.arm(TOKEN, "buyer", &read), (409, json!("consent")));
        bench.moved(|now| {
            now.echo.version = plugin().version;
            now.echo.digest = "b".repeat(64);
        });
        assert_eq!(bench.arm(TOKEN, "buyer", &read), (409, json!("consent")));
        assert!(!armed_at(&bench, "buyer"));
    }

    /// An arm moves the proposal: arming it again has none to arm.
    #[test]
    fn arming_twice_arms_once() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(TOKEN, "buyer", &digest).0, 200);
        let mac =
            std::fs::read(key("buyer").dir(bench.desk.path()).join("row.json")).expect("its row");
        assert_eq!(bench.arm(TOKEN, "buyer", &digest), (404, json!("proposal")));
        assert_eq!(bench.form(TOKEN, "buyer").1["error"], "proposal");
        let again =
            std::fs::read(key("buyer").dir(bench.desk.path()).join("row.json")).expect("its row");
        assert_eq!(mac, again);
    }

    /// An armed key proposed anew arms on the new form alone, and the new row
    /// stands in the old one's place.
    #[test]
    fn an_armed_key_proposed_again_arms_on_its_new_form_alone() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "Buys SPY.");
        let first = bench.digest("buyer");
        assert_eq!(bench.arm(TOKEN, "buyer", &first).0, 200);
        bench.loaded();
        let row = |bench: &Bench| {
            registry::Index::read(&bench.desk.vault)
                .expect("the index")
                .rows["seat:desk/echo/buyer"]
                .mac
                .clone()
        };
        let was = row(&bench);
        bench.propose("buyer", "child", "Buys SPY, twice.");
        let second = bench.digest("buyer");
        assert_ne!(first, second);
        assert_eq!(bench.arm(TOKEN, "buyer", &first), (409, json!("consent")));
        assert_eq!(row(&bench), was);
        assert_eq!(bench.arm(TOKEN, "buyer", &second).0, 200);
        assert_ne!(row(&bench), was);
        bench.loaded();
        assert!(bench.in_force("buyer"));
    }

    /// Arming needs the open vault, a sim row's too: nothing moves under a
    /// locked one.
    #[test]
    fn an_arm_under_a_locked_vault_is_409_locked() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        let locked = opened(&bench.desk);
        locked.lock();
        bench.moved(|now| now.vault = Some(locked));
        assert_eq!(bench.arm(TOKEN, "buyer", &digest), (409, json!("locked")));
        assert!(!armed_at(&bench, "buyer") && proposed_at(&bench, "buyer"));
    }

    /// A page's token, the by-hand page token among them, is refused at
    /// admission: no handler hears it.
    #[test]
    fn a_page_cannot_arm() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        for token in ["test-page", HAND] {
            assert_eq!(
                bench.arm(token, "buyer", &digest),
                (403, json!("scope")),
                "{token}"
            );
        }
        assert!(!armed_at(&bench, "buyer") && proposed_at(&bench, "buyer"));
    }

    /// The arm form is the kernel's lines, the plugin's words, their digest,
    /// the refusals' words and whether it takes the by-hand token, read on
    /// every token: never an account's balance, position or order.
    #[test]
    fn the_arm_form_reveals_no_balance_position_or_order() {
        let bench = Bench::new(as_is);
        bench.propose("buyer", "child", "Buys SPY.");
        let form = bench
            .desk
            .rt
            .block_on(bench.lanes.form("desk", "echo", "buyer"))
            .expect("a form");
        for token in [TOKEN, AGENT, "test-page", "test-sheet"] {
            let (status, read) = bench.form(token, "buyer");
            assert_eq!(status, 200, "{token}");
            let members: Vec<&str> = read
                .as_object()
                .expect("an object")
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(members, ["by_hand", "digest", "lines", "refusals", "says"]);
            assert_eq!(read["lines"], json!(form.lines));
            assert_eq!(read["refusals"], json!([]));
            assert_eq!(read["by_hand"], json!(false));
            assert!((read["lines"].as_array().expect("lines").iter()).all(|l| l["n"] != json!(10)));
        }
        assert_eq!(bench.form(TOKEN, "nobody").1["error"], "proposal");
    }
}

/// Arming starts the bytes armed, and only those: a heavy test, as it
/// starts a program.
// `taji_host::child::armed` refuses every armed child on Windows until its sandbox's probe (P3).
#[cfg(all(test, not(windows)))]
mod heavy_arm {
    use std::sync::Arc;

    use super::tests::{Bench, key, program};
    use crate::strategies::armed::heavy_children::{Clocked, home, pid};
    use crate::strategies::registry;
    use crate::trading::Wake;
    use crate::wire::tests::TOKEN;

    /// A bench whose armed children start unsandboxed on `clocked`.
    fn bench(clocked: &Clocked) -> Bench {
        Bench::with(super::tests::as_is, |strategies| {
            let gate = Arc::new(|| Ok(taji_host::Backend::Unsandboxed));
            strategies.children_under(gate, clocked.handle());
        })
    }

    /// A child program that says its hello, writes `mark` to `ran` in its
    /// home each start, and answers each call `null` until its stdin closes.
    fn marking(mark: &str) -> String {
        format!(
            r#"#!/bin/sh
printf '%s\n' '{{"hello":"taji-automation/1"}}'
read -r hello
printf '%s\n' "$$" > "$HOME/pid"
printf '%s\n' '{mark}' >> "$HOME/ran"
while read -r line; do
    case "$line" in
    '{{"id":'*) id=${{line#'{{"id":'}}; printf '{{"id":%s,"ok":null}}\n' "${{id%%,*}}" ;;
    esac
done
"#
        )
    }

    /// A plugin rebuilt after you armed it proposes its new program: the row
    /// keeps running the bytes you armed, and the new ones start only once
    /// you arm them.
    #[test]
    fn a_rebuilt_binary_is_not_started_until_armed_again() {
        let clocked = Clocked::new();
        let mut bench = bench(&clocked);
        program(&bench.desk, &marking("first"));
        bench.propose("buyer", "child", "");
        let first = bench.digest("buyer");
        assert_eq!(bench.arm(TOKEN, "buyer", &first).0, 200);
        bench.loaded();
        let ran = home(&bench.desk, &key("buyer")).join("ran");
        let read = || std::fs::read_to_string(&ran).unwrap_or_default();
        taji_types::testing::until("the armed program ran", || read() == "first\n");

        program(&bench.desk, &marking("rebuilt"));
        bench.propose("buyer", "child", "");
        bench.loaded();
        let snapshot = key("buyer")
            .dir(bench.desk.path())
            .join("snapshot")
            .join("program");
        assert_eq!(
            std::fs::read_to_string(&snapshot).expect("its snapshot"),
            marking("first")
        );
        assert_eq!(read(), "first\n", "the rebuild started nothing");

        let rebuilt = bench.digest("buyer");
        assert_ne!(first, rebuilt);
        assert_eq!(bench.arm(TOKEN, "buyer", &rebuilt).0, 200);
        bench.loaded();
        taji_types::testing::until("the rebuild ran once armed", || {
            read().ends_with("rebuilt\n")
        });
        bench.desk.rt.block_on(bench.state.stop_children());
    }

    /// An arm that fails once its proposal moved (`registry::arm` replaces
    /// `snapshot/` before the row is signed) leaves the old row facing new
    /// bytes: its next start finds the snapshot not as armed, holds the row
    /// `program_changed`, and never runs them under the old consent.
    #[test]
    fn a_snapshot_moved_before_its_row_is_signed_is_held_and_never_runs() {
        let clocked = Clocked::new();
        let mut bench = bench(&clocked);
        program(&bench.desk, &marking("first"));
        bench.propose("buyer", "child", "");
        let first = bench.digest("buyer");
        assert_eq!(bench.arm(TOKEN, "buyer", &first).0, 200);
        bench.loaded();
        let ran = home(&bench.desk, &key("buyer")).join("ran");
        let read = || std::fs::read_to_string(&ran).unwrap_or_default();
        taji_types::testing::until("the armed program ran", || read() == "first\n");

        program(&bench.desk, &marking("unsigned"));
        bench.propose("buyer", "child", "");
        // The move a commit makes before it signs, with no signing after it.
        registry::arm(&key("buyer").dir(bench.desk.path())).expect("moved");
        let running = pid(&bench.desk, &key("buyer"), None);
        let killed = std::process::Command::new("kill")
            .args(["-KILL", &running])
            .status()
            .expect("kill ran");
        assert!(killed.success());
        clocked.advance(&bench.desk, std::time::Duration::from_secs(1));
        loop {
            match bench.wakes.recv_timeout(taji_types::testing::HANG) {
                Ok(Wake::Children) => break,
                Ok(_) => {}
                Err(e) => panic!("no child turned off: {e}"),
            }
        }
        let applied = bench
            .state
            .children_woke(Some(&bench.desk.vault), bench.desk.tokio());
        if let Some(applied) = applied {
            bench.desk.rt.block_on(applied);
        }
        let held = bench.conditions("buyer").expect("held");
        assert_eq!(held, "its program changed after you armed it");
        assert!(!bench.in_force("buyer"));
        assert_eq!(read(), "first\n", "the unsigned bytes never ran");
        bench.desk.rt.block_on(bench.state.stop_children());
    }
}
