//! Halt and disarm: anyone's to ask, the agent's included (A2); `resume`
//! is [`super::Strategies::resume`]'s on the kernel's loop, your agent's
//! lifting its own hold alone.
//!
//! [`Lanes::halt`] holds a row on the seated root as its caller (`Person` on
//! `local`, a page, the sheet or a phone, `Agent` on the agent token): from
//! then on its orders are refused, its unfilled entries are cancelled, and
//! the exits Taji holds for its filled entries still fire (2b's `hold`). The
//! hold is signed into the vault's index after it stands, keeping the first
//! reason a holder gave; under a locked vault it stands in `holds.json`
//! until the unlock signs it. A repeat holds nothing new and cancels what
//! still works. [`Lanes::disarm`] holds the row the same way, reason
//! `disarmed`, then takes its key out of the index with its holds and
//! conditions and removes its `row.json` and `snapshot/` (`state/` stays):
//! the kernel's next load stops its child and takes it out of force, and
//! only then lifts every hold on it on the root that `taji` may lift
//! (yours, your agent's, the kernel's): a key armed again from a new
//! proposal starts in force, before a restart and after it. A plugin's own
//! hold stays until the plugin releases it. Its positions and the exits
//! over them stay under the key. Your agent's disarm of a row you held
//! leaves your hold's reason in the index under its key
//! ([`registry::Index::halted`]): your agent's arm of that key parks for
//! your approval until you have armed it.
//! Neither names the door: no route sends as a strategy.

use taji_trading::strategy::Holder;
use taji_trading::{Held, TradingRoot};

use super::arm::Refused;
use super::lane::Lanes;
use super::registry::{self, Index, Key, REASON_BYTES};
use super::{Hold, held_event};
use crate::wire::events::{StrategyHold, StrategyHolder};

/// Who halts or disarms: never the kernel, never a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    /// You: `local`, a page, the sheet or a phone.
    Person,
    /// Your agent.
    Agent,
}

impl By {
    #[must_use]
    pub const fn holder(self) -> StrategyHolder {
        match self {
            By::Person => StrategyHolder::Person,
            By::Agent => StrategyHolder::Agent,
        }
    }

    const fn held_as(self) -> Holder {
        match self {
            By::Person => Holder::Person,
            By::Agent => Holder::Agent,
        }
    }

    /// A halt's reason when its body gives none.
    const fn reason(self) -> &'static str {
        match self {
            By::Person => "halted by you",
            By::Agent => "halted by your agent",
        }
    }
}

/// What a disarm leaves its hold's reason as.
pub const DISARMED: &str = "disarmed";

/// A row held by its halt or its disarm.
#[derive(Debug, Clone)]
pub struct Stopped {
    /// `seat:<desk>/<plugin>/<name>`.
    pub key: String,
    pub by: By,
    /// The reason its hold stands on: the first its holder gave.
    pub reason: String,
    /// What the hold found and did.
    pub held: Held,
    /// The `strategy_held` row to tell, where this hold is new.
    pub told: Option<(Hold, StrategyHold)>,
}

impl Lanes {
    /// `plugin`'s row `name` on `desk` halted by `by` for `reason`, at most
    /// [`REASON_BYTES`].
    ///
    /// # Errors
    /// 400 `bad_ask` for no key or a longer reason, 404 `not_found` for a key
    /// no row is armed under, 409 `parked` while no root is seated.
    pub async fn halt(
        &self,
        (desk, plugin, name): (&str, &str, &str),
        by: By,
        reason: Option<String>,
    ) -> Result<Stopped, Refused> {
        let key = key(desk, plugin, name)?;
        let reason = reason
            .filter(|reason| !reason.trim().is_empty())
            .unwrap_or_else(|| by.reason().into());
        if reason.len() > REASON_BYTES {
            return Err(Refused::BadAsk(format!(
                "a halt's reason is at most {REASON_BYTES} bytes"
            )));
        }
        let (root, account, vault) = {
            let seated = self.seated();
            let row = (seated.rows.get(&key.seat()))
                .ok_or_else(|| Refused::NotFound(format!("no strategy {} is armed", key.seat())))?;
            let account = row.armed_as.account.clone();
            let vault = seated.told.as_ref().and_then(|told| (told.vault)());
            (seated.root.clone(), account, vault)
        };
        let root = root.ok_or_else(parked)?;
        let open = vault.as_deref().filter(|vault| !vault.is_locked());
        Ok(stop(&root, open, &key, Some(account), by, &reason).await)
    }

    /// `plugin`'s row `name` on `desk` disarmed by `by`.
    ///
    /// # Errors
    /// 400 `bad_ask` for no key, 404 `not_found` for a key with no row,
    /// 409 `locked` or `unsealed` without the open vault and 409 `parked`
    /// while no root is seated, nothing held; else the vault's or the
    /// filesystem's, the row held and still armed.
    pub async fn disarm(
        &self,
        (desk, plugin, name): (&str, &str, &str),
        by: By,
    ) -> Result<Stopped, Refused> {
        let key = key(desk, plugin, name)?;
        let none = || Refused::NotFound(format!("no strategy {} is armed", key.seat()));
        let (root, told, account) = {
            let seated = self.seated();
            let account = (seated.rows.get(&key.seat())).map(|row| row.armed_as.account.clone());
            (
                seated.root.clone(),
                seated.told.clone().ok_or_else(none)?,
                account,
            )
        };
        let vault = (told.vault)();
        let open = vault.as_deref().filter(|vault| !vault.is_locked());
        let indexed = open.is_some_and(|vault| {
            Index::read(vault).is_ok_and(|index| index.rows.contains_key(&key.source()))
        });
        if !(indexed || registry::row_file(&told.state_dir, &key).is_file()) {
            return Err(none());
        }
        let vault = open.ok_or_else(|| Refused::Registry(registry::closed(&told.state_dir)))?;
        let root = root.ok_or_else(parked)?;
        let yours = (root.held(&key.seat()).remove(&Holder::Person)).or_else(|| {
            let index = Index::read(vault).ok()?;
            index
                .rows
                .get(&key.source())?
                .holds
                .get(&Holder::Person)
                .cloned()
        });
        let halted = yours.filter(|_| by == By::Agent);
        let stopped = stop(&root, Some(vault), &key, account, by, DISARMED).await;
        registry::disarm(&told.state_dir, vault, &key, halted.as_deref())
            .map_err(Refused::Registry)?;
        Ok(stopped)
    }
}

/// `key` held on `root` as `by` for `reason`, signed into `vault`'s index
/// where it is open and the index names no hold of that holder yet.
async fn stop(
    root: &TradingRoot,
    vault: Option<&taji_secrets::UnlockedVault>,
    key: &Key,
    account: Option<String>,
    by: By,
    reason: &str,
) -> Stopped {
    let seat = key.seat();
    let first = root.held(&seat).get(&by.held_as()).cloned();
    let asked = match by {
        By::Person => root.hold_as_person(&seat, reason).await,
        By::Agent => root.hold_as_agent(&seat, reason).await,
    };
    let held = asked.unwrap_or_else(|unwritten| {
        log::error!("strategies: {}", unwritten.error);
        unwritten.held
    });
    if let Some(vault) = vault {
        sign(vault, &key.source(), by.held_as(), reason);
    }
    let reason = first.clone().unwrap_or_else(|| reason.to_string());
    let told = (first.is_none())
        .then_some(account)
        .flatten()
        .map(|account| {
            let hold = Hold {
                seat,
                account,
                holder: by.holder(),
                reason: reason.clone(),
                conditions: Vec::new(),
            };
            let event = held_event(&hold, &held);
            (hold, event)
        });
    Stopped {
        key: key.source(),
        by,
        reason,
        held,
        told,
    }
}

/// `holder`'s hold on `key` signed into `vault`'s index where it names none:
/// a failure is logged, and the unlock signs what `holds.json` shows.
fn sign(vault: &taji_secrets::UnlockedVault, key: &str, holder: Holder, reason: &str) {
    let signed = Index::read(vault).and_then(|mut index| {
        let new = (index.rows.get(key)).is_some_and(|entry| !entry.holds.contains_key(&holder));
        if new && index.hold(key, holder, reason) {
            index.write(vault)?;
        }
        Ok(())
    });
    if let Err(e) = signed {
        log::error!("strategies: {key}'s hold is not signed ({})", e.word());
    }
}

fn key(desk: &str, plugin: &str, name: &str) -> Result<Key, Refused> {
    Key::new(desk, plugin, name)
        .map_err(|_| Refused::BadAsk(format!("{desk}/{plugin}/{name} is no strategy's key")))
}

fn parked() -> Refused {
    Refused::Parked("Taji's trading is starting: ask again in a moment".into())
}

#[cfg(test)]
pub(crate) mod tests {
    use rust_decimal::Decimal;
    use serde_json::{Value, json};
    use taji_brokerage::EquitySession;
    use taji_brokerage::intent::{Exec, Instrument, OcaMode, OrderKind, Side, Stop, Tif, Tranche};
    use taji_trading::TradingModel;
    use taji_trading::strategy::Holder;

    use super::By;
    use crate::strategies::arm::tests::{
        Bench, armed_at, armed_locally, as_is, held_events, key, opened, proposal, switch,
    };
    use crate::strategies::lane::Lane;
    use crate::strategies::registry::{Index, KernelWhy};
    use crate::wire::tests::{AGENT, HAND, HAND_SHEET, TOKEN};

    /// Who holds `name` on the seated root, and why.
    pub(crate) fn held(bench: &Bench, name: &str) -> std::collections::BTreeMap<Holder, String> {
        bench.state.root().held(&key(name).seat())
    }

    /// The holds the vault's index states for `name`.
    pub(crate) fn signed(bench: &Bench, name: &str) -> std::collections::BTreeMap<Holder, String> {
        let index = Index::read(&bench.desk.vault).expect("the index");
        (index.rows.get(&key(name).source()))
            .map(|entry| entry.holds.clone())
            .unwrap_or_default()
    }

    /// `name` proposed by echo to run in its own process, armed on `local`.
    pub(crate) fn armed_process(bench: &mut Bench, name: &str) {
        bench.propose(name, "process", "");
        let digest = bench.digest(name);
        assert_eq!(bench.arm(TOKEN, name, &digest).0, 200);
        bench.loaded();
        assert!(bench.in_force(name));
    }

    /// Echo's lane asks `kind` of its row `name` with `body`.
    fn on_lane(bench: &Bench, kind: &str, name: &str, body: Value) -> Value {
        lane_asked(bench, kind, name, body).expect("answered")
    }

    /// `kind` asked on echo's lane for `name`, with `body`'s other members.
    pub(crate) fn lane_asked(
        bench: &Bench,
        kind: &str,
        name: &str,
        mut body: Value,
    ) -> Result<Value, taji_plugin::Refusal> {
        body["automation"] = format!("desk/{name}").into();
        let asked = (bench.lanes).ask(&Lane::Plugin("echo".into()), kind, body);
        bench.desk.rt.block_on(asked)
    }

    /// The `strategy_held` rows `holder` made.
    pub(crate) fn told_by(bench: &Bench, holder: &str) -> Vec<Value> {
        (held_events(bench).into_iter())
            .filter(|row| row["strategy"]["holder"] == holder)
            .collect()
    }

    /// A page's token arms and resumes nothing, the by-hand page token's
    /// included: admission refuses each (the window arms in its sheet).
    #[test]
    fn a_page_token_cannot_arm_or_resume() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        bench.propose("seller", "child", "");
        let digest = bench.digest("seller");
        for token in ["test-page", HAND] {
            let resumed = bench.asked(token, "buyer", "resume");
            assert_eq!(resumed, (403, json!("scope")), "{token}");
            assert_eq!(
                bench.arm(token, "seller", &digest),
                (403, json!("scope")),
                "{token}"
            );
        }
        assert!(!armed_at(&bench, "seller"));
    }

    /// A2: the agent halts as itself, and disarms.
    #[test]
    fn the_agent_may_halt_and_disarm() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let (status, halted) = bench.act(AGENT, "buyer", "halt", json!({"reason": "too fast"}));
        assert_eq!(status, 200, "{halted}");
        assert_eq!(
            (&halted["holder"], &halted["reason"], &halted["state"]),
            (&json!("agent"), &json!("too fast"), &json!("held"))
        );
        assert_eq!(
            held(&bench, "buyer")
                .get(&Holder::Agent)
                .map(String::as_str),
            Some("too fast")
        );
        assert_eq!(
            signed(&bench, "buyer")
                .get(&Holder::Agent)
                .map(String::as_str),
            Some("too fast")
        );

        let (status, disarmed) = bench.act(AGENT, "buyer", "disarm", json!({}));
        assert_eq!(status, 200, "{disarmed}");
        assert_eq!(
            (&disarmed["state"], &disarmed["holder"]),
            (&json!("disarmed"), &json!("agent"))
        );
        assert!(!armed_at(&bench, "buyer"));
        let index = Index::read(&bench.desk.vault).expect("the index");
        assert!(!index.rows.contains_key(&key("buyer").source()));
        assert!(!bench.in_force("buyer"));
    }

    /// A plugin's own hold is its own: your resume lifts yours, never it.
    #[test]
    fn resume_never_lifts_a_source_hold() {
        let mut bench = Bench::new(as_is);
        armed_process(&mut bench, "buyer");
        on_lane(&bench, "hold", "buyer", json!({"reason": "its own"}));
        bench.loaded();
        let (status, resumed) = bench.asked(TOKEN, "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(resumed["released"], json!([]));
        assert_eq!(
            (&resumed["source"], &resumed["state"]),
            (&json!("its own"), &json!("held"))
        );
        let holds = held(&bench, "buyer");
        assert_eq!(holds.keys().collect::<Vec<_>>(), [&Holder::Source]);
        assert_eq!(
            signed(&bench, "buyer").keys().collect::<Vec<_>>(),
            [&Holder::Source]
        );
        // The plugin lifts its own, and the row is back in force.
        on_lane(&bench, "release", "buyer", json!({}));
        assert!(held(&bench, "buyer").is_empty());
    }

    /// O2: a sim account whose approvals are on resumes by hand alone, and
    /// by-hand resuming is closed with arming.
    #[test]
    fn a_local_resume_on_an_approvals_on_sim_account_is_403_hand() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let vault = opened(&bench.desk);
        switch(&mut bench, true, Some(&vault));
        for token in [TOKEN, "test-sheet"] {
            let resumed = bench.asked(token, "buyer", "resume");
            assert_eq!(resumed, (403, json!("hand")), "{token}");
        }
        let resumed = bench.asked(HAND_SHEET, "buyer", "resume");
        assert_eq!(resumed, (409, json!("live_closed")));
        assert!(!bench.in_force("buyer"));
        assert!(held(&bench, "buyer").contains_key(&Holder::Kernel));
    }

    /// Your agent's halt is lifted by your resume, on `local` or the sheet,
    /// or your agent's own: never by a page, or the plugin's own release.
    #[test]
    fn an_agents_halt_is_lifted_by_a_resume_never_the_plugins_release() {
        let mut bench = Bench::new(as_is);
        armed_process(&mut bench, "buyer");
        assert_eq!(bench.asked(AGENT, "buyer", "halt").0, 200);
        for token in ["test-page", HAND] {
            let resumed = bench.asked(token, "buyer", "resume");
            assert_eq!(resumed, (403, json!("scope")), "{token}");
        }
        let released = on_lane(&bench, "release", "buyer", json!({}));
        assert_eq!(released, json!({"released": false}));
        assert!(held(&bench, "buyer").contains_key(&Holder::Agent));

        let (status, resumed) = bench.asked("test-sheet", "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(resumed["released"], json!(["agent"]));
        assert_eq!(resumed["state"], "armed");
        assert!(held(&bench, "buyer").is_empty());
        assert!(signed(&bench, "buyer").is_empty());
    }

    #[test]
    fn a_local_resume_lifts_your_halt_on_an_approvals_off_sim_row() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let (status, halted) = bench.asked(TOKEN, "buyer", "halt");
        assert_eq!(status, 200, "{halted}");
        assert_eq!(
            (&halted["holder"], &halted["reason"]),
            (&json!("person"), &json!("halted by you"))
        );
        let (status, resumed) = bench.asked(TOKEN, "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(
            resumed,
            json!({
                "key": "seat:desk/echo/buyer", "state": "armed", "released": ["person"],
                "lifted": [], "conditions": [], "source": null,
            })
        );
        assert!(held(&bench, "buyer").is_empty());
        assert!(signed(&bench, "buyer").is_empty());
        assert!(bench.in_force("buyer"));
    }

    /// K4a's crashed row is listed held `crashed` and comes back in force
    /// through the route.
    #[test]
    fn a_resume_lifts_crashed_through_the_route() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let mut index = Index::read(&bench.desk.vault).expect("the index");
        let entry = index
            .rows
            .get_mut(&key("buyer").source())
            .expect("its entry");
        entry.kernel.insert(KernelWhy::Crashed);
        index.write(&bench.desk.vault).expect("written");
        bench.loaded();
        assert!(!bench.in_force("buyer"));
        assert!(held(&bench, "buyer").contains_key(&Holder::Kernel));
        let rows = serde_json::to_value(bench.state.strategies_listed()).expect("JSON");
        let row = (rows.as_array().into_iter().flatten())
            .find(|row| row["name"] == "buyer")
            .unwrap_or_else(|| panic!("buyer listed: {rows}"));
        assert_eq!(
            (&row["state"], &row["conditions"]),
            (&json!("held"), &json!(["crashed"])),
            "{row}"
        );

        let (status, resumed) = bench.asked(TOKEN, "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(
            (&resumed["lifted"], &resumed["state"]),
            (&json!(["crashed"]), &json!("armed"))
        );
        assert!(bench.in_force("buyer"));
        assert!(held(&bench, "buyer").is_empty());
    }

    /// `plugin_off` is lifted by a resume once its plugin is on, never before.
    #[test]
    fn resume_lifts_plugin_off_once_its_plugin_is_on() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        bench.moved(|now| now.echo.off = true);
        bench.loaded();
        let (status, resumed) = bench.asked(TOKEN, "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(
            (&resumed["lifted"], &resumed["conditions"]),
            (&json!([]), &json!(["plugin_off"]))
        );
        bench.moved(|now| now.echo.off = false);
        bench.loaded();
        assert!(!bench.in_force("buyer"), "turning it on lifts nothing");
        let (status, resumed) = bench.asked(TOKEN, "buyer", "resume");
        assert_eq!(status, 200, "{resumed}");
        assert_eq!(
            (&resumed["lifted"], &resumed["state"]),
            (&json!(["plugin_off"]), &json!("armed"))
        );
        assert!(bench.in_force("buyer"));
    }

    /// A second halt holds nothing new: its first reason stands, and one
    /// event is told.
    #[test]
    fn halting_twice_holds_once() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let first = bench.act(TOKEN, "buyer", "halt", json!({"reason": "first"}));
        let second = bench.act(TOKEN, "buyer", "halt", json!({"reason": "second"}));
        assert_eq!((first.0, second.0), (200, 200));
        assert_eq!(second.1["reason"], "first");
        assert_eq!(
            signed(&bench, "buyer")
                .get(&Holder::Person)
                .map(String::as_str),
            Some("first")
        );
        assert_eq!(told_by(&bench, "person").len(), 1);
    }

    /// One `strategy_held` row for your halt and one for your agent's,
    /// however often the registry loads again after.
    #[test]
    fn a_halt_is_told_once_for_a_person_and_for_an_agent() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        assert_eq!(bench.asked(TOKEN, "buyer", "halt").0, 200);
        assert_eq!(bench.asked(AGENT, "buyer", "halt").0, 200);
        bench.loaded();
        bench.loaded();
        let person = told_by(&bench, "person");
        let agent = told_by(&bench, "agent");
        assert_eq!((person.len(), agent.len()), (1, 1), "{person:?} {agent:?}");
        assert_eq!(person[0]["words"], "halted by you");
        assert_eq!(agent[0]["strategy"]["key"], "desk/echo/buyer");
    }

    /// A disarmed key arms again only from a new proposal, and starts in
    /// force with no hold: the same after the root is built again and the
    /// registry loaded afresh.
    #[test]
    fn disarm_then_arm_again_needs_a_fresh_propose() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(TOKEN, "buyer", &digest).0, 200);
        assert_eq!(bench.asked(TOKEN, "buyer", "disarm").0, 200);
        assert_eq!(bench.arm(TOKEN, "buyer", &digest), (404, json!("proposal")));
        bench.propose("buyer", "child", "");
        let again = bench.digest("buyer");
        assert_eq!(bench.arm(TOKEN, "buyer", &again).0, 200);
        bench.loaded();
        assert!(bench.in_force("buyer"));
        assert_eq!(held(&bench, "buyer"), Default::default());

        let echo = (bench.now.lock().expect("now").echo).clone();
        let fresh = crate::strategies::Strategies::over(
            bench.desk.path(),
            Some(&bench.desk.vault),
            std::sync::Arc::new(move |id| (id == "echo").then(|| echo.clone())),
        );
        assert!(!(fresh.signed_holds().iter()).any(|(seat, ..)| *seat == key("buyer").seat()));
        assert!(fresh.armed(&key("buyer").seat()).is_some());
        bench.desk.rebuilt(&mut bench.state, &bench.wakes);
        bench.loaded();
        assert!(bench.in_force("buyer"));
        assert_eq!(held(&bench, "buyer"), Default::default());
    }

    /// A row disarmed while you and your agent held it, armed again from a
    /// new proposal, carries neither hold.
    #[test]
    fn a_row_disarmed_while_held_is_armed_again_unheld() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        assert_eq!(bench.asked(TOKEN, "buyer", "halt").0, 200);
        assert_eq!(bench.asked(AGENT, "buyer", "halt").0, 200);
        assert_eq!(held(&bench, "buyer").len(), 2);
        assert_eq!(bench.asked(AGENT, "buyer", "disarm").0, 200);
        assert_eq!(held(&bench, "buyer"), Default::default());
        armed_locally(&mut bench, "buyer");
        assert_eq!(held(&bench, "buyer"), Default::default());
    }

    /// Between a disarm and the load that takes its row out of force, the
    /// row is held: its place is 409 `held`. Once out, the lane reaches it
    /// no more and no hold is left.
    #[test]
    fn a_disarm_holds_its_row_until_it_leaves_force() {
        let mut bench = Bench::new(as_is);
        trading(&mut bench, "buyer");
        let disarmed = bench.lanes.disarm(("desk", "echo", "buyer"), By::Person);
        bench.desk.rt.block_on(disarmed).expect("disarmed");
        assert!(bench.in_force("buyer"));
        let (_, during) = place_of(&bench, "buyer", &buy(95));
        let refusal = during.expect_err("refused");
        assert_eq!((refusal.status, refusal.error.as_str()), (409, "held"));

        bench.loaded();
        assert!(!bench.in_force("buyer"));
        assert_eq!(held(&bench, "buyer"), Default::default());
        let after = lane_asked(&bench, "facts", "buyer", json!({}));
        let refusal = after.expect_err("no row");
        assert_eq!((refusal.status, refusal.error.as_str()), (403, "lane"));
    }

    /// Each verb on a key no row has is 404 `not_found`, and on no key 400 `bad_ask`.
    #[test]
    fn each_verb_on_an_unknown_key_is_refused() {
        let mut bench = Bench::new(as_is);
        for verb in ["halt", "disarm", "resume"] {
            assert_eq!(
                bench.asked(TOKEN, "nobody", verb),
                (404, json!("not_found")),
                "{verb}"
            );
            assert_eq!(
                bench.asked(TOKEN, "Nobody", verb),
                (400, json!("bad_ask")),
                "{verb}"
            );
        }
        let long = "x".repeat(41);
        armed_locally(&mut bench, "buyer");
        let (status, answer) = bench.act(TOKEN, "buyer", "halt", json!({"reason": long}));
        assert_eq!((status, &answer["error"]), (400, &json!("bad_ask")));
        let (status, answer) = bench.act(TOKEN, "buyer", "halt", json!({"why": "no"}));
        assert_eq!((status, &answer["error"]), (400, &json!("bad_ask")));
        assert!(held(&bench, "buyer").is_empty());
    }

    /// A disarm needs the open vault, as a resume does: a halt does not.
    #[test]
    fn under_a_locked_vault_a_halt_holds_and_a_disarm_or_resume_is_409_locked() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let locked = opened(&bench.desk);
        locked.lock();
        bench.moved(|now| now.vault = Some(locked));
        assert_eq!(bench.asked(TOKEN, "buyer", "halt").0, 200);
        assert!(held(&bench, "buyer").contains_key(&Holder::Person));
        assert!(signed(&bench, "buyer").is_empty());
        assert_eq!(
            bench.asked(TOKEN, "buyer", "disarm"),
            (409, json!("locked"))
        );
        assert_eq!(
            bench.asked(TOKEN, "buyer", "resume"),
            (409, json!("locked"))
        );
        assert!(armed_at(&bench, "buyer"));
        assert!(held(&bench, "buyer").contains_key(&Holder::Person));
    }

    /// Approvals turned on under a locked vault hold the row unsigned: until
    /// the unlock signs it, turning them off is refused (a restart would
    /// forget the hold).
    #[test]
    fn an_unsigned_approvals_on_refuses_turning_approvals_off() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        let account = bench.desk.account.clone();
        assert!(!bench.state.unsigned_approvals_on(&account));
        let locked = opened(&bench.desk);
        locked.lock();
        switch(&mut bench, true, Some(&locked));
        assert!(bench.state.unsigned_approvals_on(&account));
        let path = bench.desk.path().to_path_buf();
        let applied = bench
            .state
            .opened(&path, opened(&bench.desk), bench.desk.tokio());
        if let Some(applied) = applied {
            bench.desk.rt.block_on(applied);
        }
        assert!(!bench.state.unsigned_approvals_on(&account));
    }

    /// `name` armed on `local` to run in echo's own process, placing equity
    /// limit orders and exit pairs, SPY quoted 99 to 100 on the root's hub.
    pub(crate) fn trading(bench: &mut Bench, name: &str) {
        let mut body = proposal(&bench.desk, name, "process", "");
        body["orders"]["kinds"] = json!(["limit", "oco"]);
        bench.propose_body(body);
        let digest = bench.digest(name);
        assert_eq!(bench.arm(TOKEN, name, &digest).0, 200);
        bench.loaded();
        let root = bench.state.root();
        // Alpaca's facts read the quote, composed as the trading tests compose them; nothing reaches Alpaca.
        let _vendors = crate::wire::fixture::composed();
        let quotes = taji_brokerage::ProviderId::from_wire(taji_alpaca::source::FACTS.id)
            .expect("alpaca, composed");
        taji_trading::hub::fake::want(root.hub(), vec![quotes]);
        // Alpaca's plan streams equity on this root's hub, so the sim rests an entry.
        let realtime = taji_plugin::vendor::ClassGrant {
            access: Some(taji_brokerage::data_request::Access::Realtime),
            ..Default::default()
        };
        let equity = [(taji_brokerage::InstrumentClass::Equity, Some(realtime))].into();
        root.hub().seat_grants(taji_alpaca::provider(), equity);
        let book = (Decimal::new(99, 0), Decimal::ONE_HUNDRED);
        taji_trading::hub::fake::quote_at(root.hub(), "SPY", book, None, root.now());
    }

    /// A buy of one SPY at a limit of `at`.
    fn buy(at: i64) -> OrderKind {
        spy(
            Side::Buy,
            Some(Exec::Limit(Decimal::new(at, 0))),
            Vec::new(),
        )
    }

    /// A stop selling one SPY at 90, its take at 110: an exit pair with no entry.
    fn stop() -> OrderKind {
        let stop = Tranche {
            qty: Decimal::ONE,
            take: Some(Decimal::new(110, 0)),
            stop: Stop {
                price: Decimal::new(90, 0),
                limit: None,
                adjust: None,
            },
            oca: OcaMode::default(),
        };
        spy(Side::Sell, None, vec![stop])
    }

    fn spy(side: Side, entry: Option<Exec>, exits: Vec<Tranche>) -> OrderKind {
        OrderKind::Order {
            instrument: Instrument::Equity {
                symbol: "SPY".into(),
            },
            side,
            qty: Decimal::ONE,
            entry,
            exits,
            tif: Tif::Day,
            session: EquitySession::Regular,
            notional: None,
            effect: None,
            constraints: None,
            chase: None,
        }
    }

    /// `order` decided and placed by `name`'s lane: its intent, and the place's answer.
    fn placed(bench: &Bench, name: &str, order: &OrderKind) -> (uuid::Uuid, Value) {
        let (intent, placed) = place_of(bench, name, order);
        (intent, placed.expect("answered"))
    }

    /// `order` decided and placed by `name`'s lane: its intent, and the
    /// place's answer or refusal.
    fn place_of(
        bench: &Bench,
        name: &str,
        order: &OrderKind,
    ) -> (uuid::Uuid, Result<Value, taji_plugin::Refusal>) {
        let intent = taji_types::ids::mint("intent");
        let decision = intent.to_string();
        let decide = json!({"id": decision, "intents": [intent], "decision": "buy", "detail": {}});
        on_lane(bench, "decide", name, decide);
        let place = json!({"decision": decision, "intent": intent, "order": order});
        (intent, lane_asked(bench, "place", name, place))
    }

    /// `name`'s buy of one SPY filled at 100 (the sim fills only off a live
    /// print, which a quiet hub never streams, so the fill is journaled as a
    /// venue's lands), its stop at 90 and take at 110 over that position, and an entry
    /// resting at 95: the stop's intent, then the resting entry's.
    pub(crate) fn bought(bench: &Bench, name: &str) -> (uuid::Uuid, uuid::Uuid) {
        let (resting, answer) = placed(bench, name, &buy(95));
        assert!(answer["outcome"]["Accepted"].is_object(), "{answer}");
        let (filled, answer) = placed(bench, name, &buy(100));
        assert!(answer["outcome"]["Accepted"].is_object(), "{answer}");
        let root = bench.state.root();
        let model = TradingModel::boot(&root, &bench.desk.account);
        let fill = model.seed_fill(filled, "SPY", Decimal::ONE, Decimal::ONE_HUNDRED, "fill-1");
        bench.desk.rt.block_on(fill);
        let (stop, answer) = placed(bench, name, &stop());
        assert!(answer["outcome"]["Accepted"].is_object(), "{answer}");
        (stop, resting)
    }

    /// The account's view as its journal stands now.
    pub(crate) fn view(bench: &Bench) -> taji_trading::AccountView {
        let root = bench.state.root();
        let model = root.read_model();
        (bench.desk.rt.block_on(model.refolded(&bench.desk.account))).expect("the sim's view")
    }

    /// 2b's held stop under your halt: the row's stop over its position is
    /// left working and never cancelled, its entry resting is cancelled, its
    /// position stays, and its next place is refused. What this proves: the
    /// halt leaves the stop in force. What it leaves to G1: the stop's fire
    /// itself, which needs a live print this quiet hub never streams.
    #[test]
    fn a_halted_strategies_held_stop_still_fires() {
        let mut bench = Bench::new(as_is);
        trading(&mut bench, "buyer");
        let (stop, resting) = bought(&bench, "buyer");

        let (status, halted) = bench.asked(TOKEN, "buyer", "halt");
        assert_eq!(status, 200, "{halted}");
        assert_stopped(&bench, &halted, stop, resting);
        let (_, again) = place_of(&bench, "buyer", &buy(95));
        let refusal = again.expect_err("refused at the lane");
        assert_eq!((refusal.status, refusal.error.as_str()), (409, "held"));
    }

    /// What a halt or a disarm of [`bought`]'s row answered and left: `stop`
    /// working and uncancelled, `resting` cancelled, one SPY held.
    fn assert_stopped(bench: &Bench, answer: &Value, stop: uuid::Uuid, resting: uuid::Uuid) {
        let (id, stop) = (stop, stop.to_string());
        assert_eq!(answer["working"], json!([stop]));
        assert_eq!(
            answer["left"],
            json!([{"intent": stop, "why": "an exit pair over its position, not an entry"}])
        );
        let cancels = answer["cancelled"].as_array().expect("cancels");
        assert!(
            cancels.iter().all(|c| c["intent"] != json!(stop)),
            "{answer}"
        );
        assert_eq!(answer["positions"], json!([{"symbol": "SPY", "qty": "1"}]));
        let now = view(bench);
        assert_eq!(now.open_orders, [id]);
        let state = (now.orders.get(&resting)).map(|o| format!("{:?}", o.lifecycle.state));
        assert_eq!(state.as_deref(), Some("Canceled"));
        let spy = (now.positions.iter()).find(|p| p.instrument.id() == "SPY");
        assert_eq!(spy.map(|p| p.qty), Some(Decimal::ONE));
    }

    /// A disarm cancels the row's entries as a halt does, leaves its
    /// position and the order protecting it, and ends the row.
    #[test]
    fn a_disarm_of_a_row_with_a_working_order_and_a_position() {
        let mut bench = Bench::new(as_is);
        trading(&mut bench, "buyer");
        let (stop, resting) = bought(&bench, "buyer");

        let (status, disarmed) = bench.asked(AGENT, "buyer", "disarm");
        assert_eq!(status, 200, "{disarmed}");
        assert_eq!(disarmed["state"], "disarmed");
        assert_stopped(&bench, &disarmed, stop, resting);
        assert!(!armed_at(&bench, "buyer"));
        assert!(!bench.in_force("buyer"));
        let refused = (bench.lanes).ask(
            &Lane::Plugin("echo".into()),
            "facts",
            json!({"automation": "desk/buyer"}),
        );
        let refused = bench.desk.rt.block_on(refused).expect_err("no row");
        assert_eq!((refused.status, refused.error.as_str()), (403, "lane"));
    }
}
