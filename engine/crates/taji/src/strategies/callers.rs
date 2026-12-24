//! Who arms and resumes a strategy: `local`, the sheet, your phone inside
//! its by-hand window, your agent, and your approval of what your agent
//! parked, each as [`super::registry::ArmBy`] says; tested here through the
//! real wire.

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use serde_json::{Value, json};
    use taji_trading::strategy::Holder;

    use crate::strategies::arm::tests::{
        Bench, Mark, armed_at, armed_locally, as_is, key, live, paper_approvals_on, proposal,
        switch,
    };
    use crate::strategies::halt::tests::held;
    use crate::strategies::registry::{Index, KernelWhy, LiveGrant};
    use crate::wire::tests::{AGENT, HAND, HAND_SHEET, TOKEN, get_as};

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Verb {
        Arm,
        Resume,
    }

    /// A: sim or paper, approvals off; B: approvals on; C: live, its plugin
    /// opted in; D: live, not opted in.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Kind {
        A,
        B,
        C,
        D,
    }

    /// This system's lane gate, as the lanes are told it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Lane {
        Closed,
        Open,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    enum Caller {
        Local,
        PlainSheet,
        HandSheet,
        Page,
        PageHand,
        PhoneIn,
        PhonePast,
        Agent,
    }

    /// Whether step 3 (the agent's parked arm and resume) changes the cell.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Step {
        Kept,
        Step3,
    }

    use Caller::{Agent, HandSheet, Local, Page, PageHand, PhoneIn, PhonePast, PlainSheet};
    use Kind::{A, B, C, D};
    use Lane::{Closed, Open};
    use Step::{Kept, Step3};
    use Verb::{Arm, Resume};

    const CALLERS: [Caller; 8] = [
        Local, PlainSheet, HandSheet, Page, PageHand, PhoneIn, PhonePast, Agent,
    ];

    /// Every arm and resume admission cell: its status, and its `error`, its
    /// `state` where it answers 200, or `parked` where it parks for your
    /// approval (202). A resume finds its row armed, held by the agent where
    /// it is in force (a live row is not yet); D's row lost its plugin's
    /// opt-in after it was armed.
    #[rustfmt::skip]
    const CELLS: &[(Verb, Kind, Lane, Caller, u16, &str, Step)] = &[
        (Arm, A, Closed, Local, 200, "armed", Kept),
        (Arm, A, Closed, PlainSheet, 200, "armed", Kept),
        (Arm, A, Closed, HandSheet, 200, "armed", Kept),
        (Arm, A, Closed, Page, 403, "scope", Kept),
        (Arm, A, Closed, PageHand, 403, "scope", Kept),
        (Arm, A, Closed, PhoneIn, 200, "armed", Kept),
        (Arm, A, Closed, PhonePast, 401, "passkey", Kept),
        (Arm, A, Closed, Agent, 200, "armed", Kept),
        (Arm, A, Open, Local, 200, "armed", Kept),
        (Arm, A, Open, PlainSheet, 200, "armed", Kept),
        (Arm, A, Open, HandSheet, 200, "armed", Kept),
        (Arm, A, Open, Page, 403, "scope", Kept),
        (Arm, A, Open, PageHand, 403, "scope", Kept),
        (Arm, A, Open, PhoneIn, 200, "armed", Kept),
        (Arm, A, Open, PhonePast, 401, "passkey", Kept),
        (Arm, A, Open, Agent, 200, "armed", Kept),
        (Arm, B, Closed, Local, 403, "hand", Kept),
        (Arm, B, Closed, PlainSheet, 403, "hand", Kept),
        (Arm, B, Closed, HandSheet, 409, "live_closed", Kept),
        (Arm, B, Closed, Page, 403, "scope", Kept),
        (Arm, B, Closed, PageHand, 403, "scope", Kept),
        (Arm, B, Closed, PhoneIn, 409, "live_closed", Kept),
        (Arm, B, Closed, PhonePast, 401, "passkey", Kept),
        (Arm, B, Closed, Agent, 409, "live_closed", Step3),
        (Arm, B, Open, Local, 403, "hand", Kept),
        (Arm, B, Open, PlainSheet, 403, "hand", Kept),
        (Arm, B, Open, HandSheet, 200, "armed", Kept),
        (Arm, B, Open, Page, 403, "scope", Kept),
        (Arm, B, Open, PageHand, 403, "scope", Kept),
        (Arm, B, Open, PhoneIn, 200, "armed", Kept),
        (Arm, B, Open, PhonePast, 401, "passkey", Kept),
        (Arm, B, Open, Agent, 202, "parked", Step3),
        (Arm, C, Closed, Local, 403, "hand", Kept),
        (Arm, C, Closed, PlainSheet, 403, "hand", Kept),
        (Arm, C, Closed, HandSheet, 409, "live_closed", Kept),
        (Arm, C, Closed, Page, 403, "scope", Kept),
        (Arm, C, Closed, PageHand, 403, "scope", Kept),
        (Arm, C, Closed, PhoneIn, 409, "live_closed", Kept),
        (Arm, C, Closed, PhonePast, 401, "passkey", Kept),
        (Arm, C, Closed, Agent, 409, "live_closed", Step3),
        (Arm, C, Open, Local, 403, "hand", Kept),
        (Arm, C, Open, PlainSheet, 403, "hand", Kept),
        (Arm, C, Open, HandSheet, 200, "armed", Kept),
        (Arm, C, Open, Page, 403, "scope", Kept),
        (Arm, C, Open, PageHand, 403, "scope", Kept),
        (Arm, C, Open, PhoneIn, 200, "armed", Kept),
        (Arm, C, Open, PhonePast, 401, "passkey", Kept),
        (Arm, C, Open, Agent, 202, "parked", Step3),
        (Arm, D, Closed, Local, 403, "hand", Kept),
        (Arm, D, Closed, PlainSheet, 403, "hand", Kept),
        (Arm, D, Closed, HandSheet, 409, "live_closed", Kept),
        (Arm, D, Closed, Page, 403, "scope", Kept),
        (Arm, D, Closed, PageHand, 403, "scope", Kept),
        (Arm, D, Closed, PhoneIn, 409, "live_closed", Kept),
        (Arm, D, Closed, PhonePast, 401, "passkey", Kept),
        (Arm, D, Closed, Agent, 409, "live_closed", Step3),
        (Arm, D, Open, Local, 403, "hand", Kept),
        (Arm, D, Open, PlainSheet, 403, "hand", Kept),
        (Arm, D, Open, HandSheet, 409, "live_grant", Kept),
        (Arm, D, Open, Page, 403, "scope", Kept),
        (Arm, D, Open, PageHand, 403, "scope", Kept),
        (Arm, D, Open, PhoneIn, 409, "live_grant", Kept),
        (Arm, D, Open, PhonePast, 401, "passkey", Kept),
        (Arm, D, Open, Agent, 409, "live_grant", Step3),
        (Resume, A, Closed, Local, 200, "armed", Kept),
        (Resume, A, Closed, PlainSheet, 200, "armed", Kept),
        (Resume, A, Closed, HandSheet, 200, "armed", Kept),
        (Resume, A, Closed, Page, 403, "scope", Kept),
        (Resume, A, Closed, PageHand, 403, "scope", Kept),
        (Resume, A, Closed, PhoneIn, 200, "armed", Kept),
        (Resume, A, Closed, PhonePast, 401, "passkey", Kept),
        (Resume, A, Closed, Agent, 200, "armed", Kept),
        (Resume, A, Open, Local, 200, "armed", Kept),
        (Resume, A, Open, PlainSheet, 200, "armed", Kept),
        (Resume, A, Open, HandSheet, 200, "armed", Kept),
        (Resume, A, Open, Page, 403, "scope", Kept),
        (Resume, A, Open, PageHand, 403, "scope", Kept),
        (Resume, A, Open, PhoneIn, 200, "armed", Kept),
        (Resume, A, Open, PhonePast, 401, "passkey", Kept),
        (Resume, A, Open, Agent, 200, "armed", Kept),
        (Resume, B, Closed, Local, 403, "hand", Kept),
        (Resume, B, Closed, PlainSheet, 403, "hand", Kept),
        (Resume, B, Closed, HandSheet, 409, "live_closed", Kept),
        (Resume, B, Closed, Page, 403, "scope", Kept),
        (Resume, B, Closed, PageHand, 403, "scope", Kept),
        (Resume, B, Closed, PhoneIn, 409, "live_closed", Kept),
        (Resume, B, Closed, PhonePast, 401, "passkey", Kept),
        (Resume, B, Closed, Agent, 409, "live_closed", Step3),
        (Resume, B, Open, Local, 403, "hand", Kept),
        (Resume, B, Open, PlainSheet, 403, "hand", Kept),
        (Resume, B, Open, HandSheet, 200, "armed", Kept),
        (Resume, B, Open, Page, 403, "scope", Kept),
        (Resume, B, Open, PageHand, 403, "scope", Kept),
        (Resume, B, Open, PhoneIn, 200, "armed", Kept),
        (Resume, B, Open, PhonePast, 401, "passkey", Kept),
        (Resume, B, Open, Agent, 202, "parked", Step3),
        (Resume, C, Closed, Local, 403, "hand", Kept),
        (Resume, C, Closed, PlainSheet, 403, "hand", Kept),
        (Resume, C, Closed, HandSheet, 409, "live_closed", Kept),
        (Resume, C, Closed, Page, 403, "scope", Kept),
        (Resume, C, Closed, PageHand, 403, "scope", Kept),
        (Resume, C, Closed, PhoneIn, 409, "live_closed", Kept),
        (Resume, C, Closed, PhonePast, 401, "passkey", Kept),
        (Resume, C, Closed, Agent, 409, "live_closed", Step3),
        (Resume, C, Open, Local, 403, "hand", Kept),
        (Resume, C, Open, PlainSheet, 403, "hand", Kept),
        (Resume, C, Open, HandSheet, 200, "armed", Kept),
        (Resume, C, Open, Page, 403, "scope", Kept),
        (Resume, C, Open, PageHand, 403, "scope", Kept),
        (Resume, C, Open, PhoneIn, 200, "armed", Kept),
        (Resume, C, Open, PhonePast, 401, "passkey", Kept),
        (Resume, C, Open, Agent, 202, "parked", Step3),
        (Resume, D, Closed, Local, 403, "hand", Kept),
        (Resume, D, Closed, PlainSheet, 403, "hand", Kept),
        (Resume, D, Closed, HandSheet, 409, "live_closed", Kept),
        (Resume, D, Closed, Page, 403, "scope", Kept),
        (Resume, D, Closed, PageHand, 403, "scope", Kept),
        (Resume, D, Closed, PhoneIn, 409, "live_closed", Kept),
        (Resume, D, Closed, PhonePast, 401, "passkey", Kept),
        (Resume, D, Closed, Agent, 409, "live_closed", Step3),
        (Resume, D, Open, Local, 403, "hand", Kept),
        (Resume, D, Open, PlainSheet, 403, "hand", Kept),
        (Resume, D, Open, HandSheet, 200, "held", Kept),
        (Resume, D, Open, Page, 403, "scope", Kept),
        (Resume, D, Open, PageHand, 403, "scope", Kept),
        (Resume, D, Open, PhoneIn, 200, "held", Kept),
        (Resume, D, Open, PhonePast, 401, "passkey", Kept),
        (Resume, D, Open, Agent, 409, "live_grant", Step3),
    ];

    fn mark(kind: Kind) -> Mark {
        match kind {
            A => as_is,
            B => paper_approvals_on,
            C | D => live,
        }
    }

    /// echo opted in to trade live, or not, as the vault's index says.
    fn granted(bench: &mut Bench, on: bool) {
        let vault = &bench.desk.vault;
        let mut index = Index::read(vault).expect("the index");
        if on {
            let echo = crate::trading::automated::plugin();
            let grant = LiveGrant {
                publisher: echo.publisher,
                sha256: echo.digest,
                granted_at: taji_types::clock::now(),
            };
            index.live.insert("echo".into(), grant);
        } else {
            index.live.remove("echo");
        }
        index.write(vault).expect("written");
        bench.loaded();
    }

    /// `verb` of `name` posted by `caller`: its status, and its `error`, its
    /// `state` where it is 200, or `parked` where it is 202.
    fn by(bench: &mut Bench, caller: Caller, verb: Verb, name: &str) -> (u16, String) {
        let (path, body) = match verb {
            Arm => {
                let digest = bench.digest(name);
                ("arm", json!({ "digest": digest }))
            }
            Resume => ("resume", json!({})),
        };
        let path = format!("/verb/strategies/desk/echo/{name}/{path}");
        let body = body.to_string();
        let (fresh, stale) = bench.phone();
        let (status, answer) = match caller {
            PhoneIn => bench.post_phone(&fresh, &path, &body),
            PhonePast => bench.post_phone(&stale, &path, &body),
            _ => {
                let token = match caller {
                    Local => TOKEN,
                    PlainSheet => "test-sheet",
                    HandSheet => HAND_SHEET,
                    Page => "test-page",
                    PageHand => HAND,
                    _ => AGENT,
                };
                bench.post(token, &path, &body)
            }
        };
        let answer: Value = serde_json::from_str(&answer).expect("JSON");
        let word = match status {
            200 => &answer["state"],
            202 => &json!("parked"),
            _ => &answer["error"],
        };
        (status, word.as_str().unwrap_or_default().to_string())
    }

    #[test]
    fn every_arm_and_resume_admission_cell_is_exercised() {
        let named: BTreeSet<_> = (CELLS.iter())
            .map(|(v, k, l, c, ..)| (*v, *k, *l, *c))
            .collect();
        assert_eq!(
            (named.len(), CELLS.len()),
            (2 * 4 * 2 * CALLERS.len(), named.len())
        );
        let mut missed = Vec::new();
        for kind in [A, B, C, D] {
            for lane in [Closed, Open] {
                let mut bench = Bench::new(mark(kind));
                bench.open_lane();
                if kind != A {
                    granted(&mut bench, true);
                }
                for (n, caller) in CALLERS.iter().enumerate() {
                    let name = format!("res_{n}");
                    bench.propose(&name, "child", "");
                    let digest = bench.digest(&name);
                    assert_eq!(
                        bench.arm(HAND_SHEET, &name, &digest).0,
                        200,
                        "{kind:?} {caller:?}"
                    );
                    bench.loaded();
                    if matches!(kind, A | B) {
                        assert_eq!(bench.asked(AGENT, &name, "halt").0, 200);
                    }
                    bench.propose(&format!("arm_{n}"), "child", "");
                }
                if kind == D {
                    granted(&mut bench, false);
                }
                if lane == Closed {
                    bench.close_lane();
                }
                for (n, caller) in CALLERS.iter().enumerate() {
                    for (verb, name) in [(Arm, format!("arm_{n}")), (Resume, format!("res_{n}"))] {
                        let cell = (CELLS.iter())
                            .find(|(v, k, l, c, ..)| {
                                (*v, *k, *l, *c) == (verb, kind, lane, *caller)
                            })
                            .expect("a cell");
                        let said = by(&mut bench, *caller, verb, &name);
                        if said != (cell.4, cell.5.to_string()) {
                            missed.push(format!("{cell:?}: {said:?}"));
                        }
                    }
                }
            }
        }
        assert!(missed.is_empty(), "{missed:#?}");
        // Step 3 changes the agent's cells alone.
        let changed: Vec<_> = (CELLS.iter()).filter(|cell| cell.6 == Step3).collect();
        assert!(!changed.is_empty() && changed.iter().all(|cell| cell.3 == Agent));
    }

    #[test]
    fn the_agent_arms_a_sim_row_on_an_approvals_off_account() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        let (status, answer) = bench.arm(AGENT, "buyer", &digest);
        assert_eq!(
            (status, answer),
            (
                200,
                json!({"key": "seat:desk/echo/buyer", "state": "armed", "digest": digest})
            )
        );
        bench.loaded();
        assert!(bench.in_force("buyer"));
        assert_eq!(bench.conditions("buyer"), None);
    }

    /// The agent's row is no by-hand row: approvals turned on hold it, and
    /// the agent's resume of it then meets the closed lane gate as yours does,
    /// nothing parked.
    #[test]
    fn an_agent_armed_row_is_held_approvals_on_when_approvals_turn_on() {
        let mut bench = Bench::new(as_is);
        bench.propose("buyer", "child", "");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(AGENT, "buyer", &digest).0, 200);
        bench.loaded();
        let vault = crate::strategies::arm::tests::opened(&bench.desk);
        switch(&mut bench, true, Some(&vault));
        let index = Index::read(&bench.desk.vault).expect("the index");
        let entry = &index.rows[&key("buyer").source()];
        assert!(entry.kernel.contains(&KernelWhy::ApprovalsOn));
        assert!(!bench.in_force("buyer") || held(&bench, "buyer").contains_key(&Holder::Kernel));
        assert_eq!(
            bench.asked(AGENT, "buyer", "resume"),
            (409, json!("live_closed"))
        );
        assert_eq!(approvals(&bench), Vec::<Value>::new());
    }

    /// The agent's resume lifts its own hold and never yours: where yours
    /// stands it lifts nothing and parks for your approval.
    #[test]
    fn the_agents_resume_releases_its_own_hold_and_never_yours() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        assert_eq!(bench.asked(AGENT, "buyer", "halt").0, 200);
        let (status, resumed) = bench.asked(AGENT, "buyer", "resume");
        assert_eq!(
            (status, &resumed["released"]),
            (200, &json!(["agent"])),
            "{resumed}"
        );
        assert_eq!(held(&bench, "buyer"), Default::default());

        assert_eq!(bench.asked(TOKEN, "buyer", "halt").0, 200);
        assert_eq!(bench.asked(AGENT, "buyer", "halt").0, 200);
        assert_eq!(bench.act(AGENT, "buyer", "resume", json!({})).0, 202);
        let both: BTreeSet<_> = held(&bench, "buyer").into_keys().collect();
        assert_eq!(both, [Holder::Person, Holder::Agent].into());
        let index = Index::read(&bench.desk.vault).expect("the index");
        assert!(
            index.rows[&key("buyer").source()]
                .holds
                .contains_key(&Holder::Person)
        );
    }

    #[test]
    fn a_phone_arms_a_sim_row_within_its_by_hand_window() {
        let mut bench = Bench::new(as_is);
        let (fresh, _) = bench.phone();
        bench.propose("buyer", "child", "");
        let body = json!({ "digest": bench.digest("buyer") }).to_string();
        let (status, answer) =
            bench.post_phone(&fresh, "/verb/strategies/desk/echo/buyer/arm", &body);
        assert_eq!(status, 200, "{answer}");
        assert!(armed_at(&bench, "buyer"));
        bench.loaded();
        assert_eq!(bench.asked(AGENT, "buyer", "halt").0, 200);
        let (status, answer) =
            bench.post_phone(&fresh, "/verb/strategies/desk/echo/buyer/resume", "{}");
        assert_eq!(status, 200, "{answer}");
        assert_eq!(held(&bench, "buyer"), Default::default());
    }

    #[test]
    fn a_phone_arm_past_its_window_is_401_passkey() {
        let mut bench = Bench::new(as_is);
        let (_, stale) = bench.phone();
        bench.propose("buyer", "child", "");
        let body = json!({ "digest": bench.digest("buyer") }).to_string();
        for verb in ["arm", "resume"] {
            let path = format!("/verb/strategies/desk/echo/buyer/{verb}");
            let (status, answer) = bench.post_phone(&stale, &path, &body);
            let answer: Value = serde_json::from_str(&answer).expect("JSON");
            assert_eq!(
                (status, &answer["error"]),
                (401, &json!("passkey")),
                "{verb}"
            );
        }
        assert!(!armed_at(&bench, "buyer"));
    }

    /// Your phone inside its window arms by hand, as the by-hand sheet does:
    /// a by-hand row meets this system's lane gate, closed on every system.
    #[test]
    fn a_phone_arm_of_a_by_hand_row_is_409_live_closed() {
        for mark in [paper_approvals_on as Mark, live] {
            let mut bench = Bench::new(mark);
            let (fresh, _) = bench.phone();
            bench.propose("buyer", "child", "");
            let body = json!({ "digest": bench.digest("buyer") }).to_string();
            let (status, answer) =
                bench.post_phone(&fresh, "/verb/strategies/desk/echo/buyer/arm", &body);
            let answer: Value = serde_json::from_str(&answer).expect("JSON");
            assert_eq!((status, &answer["error"]), (409, &json!("live_closed")));
            assert!(!armed_at(&bench, "buyer"));
        }
    }

    /// An agent's disarm of a row you held leaves your hold's reason under
    /// its key: the agent's next arm of it parks for your approval, a sim
    /// row's on an account whose approvals are off too, and your approval
    /// arms it and clears that reason. Your own disarm, or one of a row only
    /// the agent held, leaves none.
    #[test]
    fn an_agent_disarm_of_a_row_you_held_leaves_your_tombstone() {
        let mut bench = Bench::new(as_is);
        let tombstone = |bench: &Bench, name: &str| {
            let index = Index::read(&bench.desk.vault).expect("the index");
            index.halted.get(&key(name).source()).cloned()
        };
        armed_locally(&mut bench, "buyer");
        let halt = json!({"reason": "not today"});
        assert_eq!(bench.act(TOKEN, "buyer", "halt", halt).0, 200);
        assert_eq!(bench.asked(AGENT, "buyer", "disarm").0, 200);
        bench.loaded();
        assert_eq!(tombstone(&bench, "buyer"), Some("not today".into()));
        bench.propose("buyer", "child", "");
        let id = parked(&mut bench, "arm", "buyer");
        assert!(!armed_at(&bench, "buyer"));
        assert_eq!(tombstone(&bench, "buyer"), Some("not today".into()));
        let (status, armed) = approve(&mut bench, HAND, &id);
        assert_eq!((status, &armed["state"]), (200, &json!("armed")), "{armed}");
        assert_eq!(tombstone(&bench, "buyer"), None);

        armed_locally(&mut bench, "seller");
        assert_eq!(bench.asked(TOKEN, "seller", "halt").0, 200);
        assert_eq!(bench.asked(TOKEN, "seller", "disarm").0, 200);
        assert_eq!(tombstone(&bench, "seller"), None);

        armed_locally(&mut bench, "trader");
        assert_eq!(bench.asked(AGENT, "trader", "halt").0, 200);
        assert_eq!(bench.asked(AGENT, "trader", "disarm").0, 200);
        assert_eq!(tombstone(&bench, "trader"), None);
        bench.loaded();
        bench.propose("trader", "child", "");
        let digest = bench.digest("trader");
        assert_eq!(bench.arm(AGENT, "trader", &digest).0, 200);
    }

    /// The sim account with its approvals on.
    fn sim_approvals_on(account: &mut taji_trading::Account) {
        account.approvals = Some(true);
    }

    /// Every approval the wire holds, read on `local`.
    fn approvals(bench: &Bench) -> Vec<Value> {
        let (status, body) = get_as(bench.addr, TOKEN, "/read/approvals");
        assert_eq!(status, 200, "{body}");
        let listed: Value = serde_json::from_str(&body).expect("JSON");
        listed.as_array().expect("a list").clone()
    }

    /// The agent's `verb` of `name`, parked: its approval's id.
    fn parked(bench: &mut Bench, verb: &str, name: &str) -> String {
        let body = match verb {
            "arm" => json!({ "digest": bench.digest(name) }),
            _ => json!({}),
        };
        let (status, answer) = bench.act(AGENT, name, verb, body);
        assert_eq!(status, 202, "{verb} {name}: {answer}");
        answer["approval"].as_str().expect("an id").into()
    }

    /// Approval `id` approved on `token`: its status and answer.
    fn approve(bench: &mut Bench, token: &str, id: &str) -> (u16, Value) {
        let (status, answer) = bench.post(token, &format!("/verb/approvals/{id}/approve"), "");
        (status, serde_json::from_str(&answer).expect("JSON"))
    }

    /// The approval `id` names, as the wire reads it.
    fn approval(bench: &Bench, id: &str) -> Value {
        (approvals(bench).into_iter())
            .find(|a| a["id"] == id)
            .expect("the approval")
    }

    /// Your agent's arm of an approvals-on sim row parks one approval whose
    /// preview is the whole arm form; your approval on the by-hand token arms
    /// it by hand under the lane test seam, in force with no condition.
    #[test]
    fn an_approved_arm_of_an_approvals_on_sim_row_arms_it_by_hand() {
        let mut bench = Bench::new(sim_approvals_on);
        bench.open_lane();
        bench.propose("buyer", "child", "Buys SPY.");
        let (_, form) = bench.form(TOKEN, "buyer");
        assert_eq!(form["by_hand"], json!(true), "{form}");
        let id = parked(&mut bench, "arm", "buyer");
        let asked = approval(&bench, &id);
        assert_eq!(
            (
                &asked["route"],
                &asked["account"],
                &asked["state"],
                &asked["preview"]
            ),
            (
                &json!("strategies/desk/echo/buyer/arm"),
                &json!(bench.desk.account),
                &json!("pending"),
                &form
            ),
            "{asked}"
        );
        assert!(!armed_at(&bench, "buyer"));

        let (status, armed) = approve(&mut bench, HAND, &id);
        assert_eq!((status, &armed["state"]), (200, &json!("armed")), "{armed}");
        assert_eq!(approval(&bench, &id)["state"], json!("done"));
        bench.loaded();
        assert!(bench.in_force("buyer"));
        assert_eq!(bench.conditions("buyer"), None);
    }

    /// One approval per strategy key, arm and resume together: a second
    /// ask of that key while one waits is 409 `busy`, nothing more parked.
    #[test]
    fn a_second_ask_of_one_key_is_409_busy() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.open_lane();
        bench.propose("buyer", "child", "");
        parked(&mut bench, "arm", "buyer");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(AGENT, "buyer", &digest), (409, json!("busy")));

        bench.propose("seller", "child", "");
        let digest = bench.digest("seller");
        assert_eq!(bench.arm(HAND_SHEET, "seller", &digest).0, 200);
        bench.loaded();
        assert_eq!(bench.asked(TOKEN, "seller", "halt").0, 200);
        parked(&mut bench, "resume", "seller");
        assert_eq!(bench.asked(AGENT, "seller", "resume"), (409, json!("busy")));
        bench.propose("seller", "child", "");
        let digest = bench.digest("seller");
        assert_eq!(bench.arm(AGENT, "seller", &digest), (409, json!("busy")));
        assert_eq!(approvals(&bench).len(), 2);
    }

    /// The account's twenty pending approvals hold: a twenty-first key's ask
    /// is 429 `approvals_full`.
    #[test]
    fn a_twenty_first_pending_ask_on_one_account_is_429_approvals_full() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.open_lane();
        for n in 0..20 {
            let name = format!("buyer_{n}");
            bench.propose(&name, "child", "");
            parked(&mut bench, "arm", &name);
        }
        bench.propose("buyer_20", "child", "");
        let digest = bench.digest("buyer_20");
        assert_eq!(
            bench.arm(AGENT, "buyer_20", &digest),
            (429, json!("approvals_full"))
        );
        assert_eq!(approvals(&bench).len(), 20);
    }

    /// Your approval measures the form again: a proposal changed since the
    /// agent parked its arm ends the approval with 409 `consent` and arms
    /// nothing.
    #[test]
    fn approving_an_arm_whose_form_changed_is_409_consent() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.open_lane();
        bench.propose("buyer", "child", "Buys SPY.");
        let id = parked(&mut bench, "arm", "buyer");
        bench.propose("buyer", "child", "Buys SPY, twice.");
        let (status, answer) = approve(&mut bench, HAND, &id);
        assert_eq!(
            (status, &answer["error"]),
            (409, &json!("consent")),
            "{answer}"
        );
        assert!(!armed_at(&bench, "buyer"));
        let ended = approval(&bench, &id);
        assert_eq!(
            (&ended["state"], &ended["result"]["status"]),
            (&json!("done"), &json!(409))
        );
    }

    /// Your approval refuses what changed meanwhile as an arm by hand would:
    /// the lane gate closed since the agent parked is 409 `live_closed`.
    #[test]
    fn approving_an_arm_after_the_lane_closed_is_409_live_closed() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.open_lane();
        bench.propose("buyer", "child", "");
        let id = parked(&mut bench, "arm", "buyer");
        bench.close_lane();
        let (status, answer) = approve(&mut bench, HAND, &id);
        assert_eq!((status, &answer["error"]), (409, &json!("live_closed")));
        assert!(!armed_at(&bench, "buyer"));
    }

    /// Nothing parks that approval could not make succeed: each refusal
    /// answers the agent at once.
    #[test]
    fn nothing_parks_that_approval_could_not_make_succeed() {
        let mut bench = Bench::new(as_is);
        bench.open_lane();
        bench.propose("runner", "process", "");
        bench.moved(|now| now.mark = paper_approvals_on);
        let digest = bench.digest("runner");
        assert_eq!(bench.arm(AGENT, "runner", &digest), (409, json!("refused")));

        bench.propose("buyer", "child", "");
        let stale = "0".repeat(64);
        assert_eq!(bench.arm(AGENT, "buyer", &stale), (409, json!("consent")));
        assert_eq!(bench.arm(AGENT, "nobody", &stale), (404, json!("proposal")));
        assert_eq!(
            bench.asked(AGENT, "nobody", "resume"),
            (404, json!("not_found"))
        );
        bench.close_lane();
        let digest = bench.digest("buyer");
        assert_eq!(
            bench.arm(AGENT, "buyer", &digest),
            (409, json!("live_closed"))
        );
        bench.open_lane();
        let locked = crate::strategies::arm::tests::opened(&bench.desk);
        locked.lock();
        bench.moved(|now| now.vault = Some(locked));
        assert_eq!(bench.arm(AGENT, "buyer", &digest), (409, json!("locked")));
        assert_eq!(approvals(&bench), Vec::<Value>::new());

        let mut bench = Bench::new(as_is);
        bench.open_lane();
        let mut uncapped = proposal(&bench.desk, "buyer", "child", "");
        uncapped["caps"]["notional_cap"] = "0".into();
        bench.propose_body(uncapped);
        bench.moved(|now| now.mark = live);
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(AGENT, "buyer", &digest), (409, json!("bounds")));
        bench.propose("seller", "child", "");
        let digest = bench.digest("seller");
        assert_eq!(
            bench.arm(AGENT, "seller", &digest),
            (409, json!("live_grant"))
        );
        assert_eq!(approvals(&bench), Vec::<Value>::new());
    }

    /// The agent's resume of a row you hold parks nothing it could not lift:
    /// under a locked vault it is 409 `locked`.
    #[test]
    fn a_resume_under_a_locked_vault_parks_nothing() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        assert_eq!(bench.asked(TOKEN, "buyer", "halt").0, 200);
        let locked = crate::strategies::arm::tests::opened(&bench.desk);
        locked.lock();
        bench.moved(|now| now.vault = Some(locked));
        assert_eq!(
            bench.asked(AGENT, "buyer", "resume"),
            (409, json!("locked"))
        );
        assert_eq!(approvals(&bench), Vec::<Value>::new());
    }

    /// Your approval of the agent's resume of a row you hold, on your phone
    /// inside its by-hand window, lifts your hold and the agent's: the row
    /// is in force again. Its preview is the row as the list reads it.
    #[test]
    fn an_approved_resume_lifts_your_hold_and_your_agents() {
        let mut bench = Bench::new(as_is);
        let (fresh, stale) = bench.phone();
        armed_locally(&mut bench, "buyer");
        assert_eq!(bench.asked(TOKEN, "buyer", "halt").0, 200);
        assert_eq!(bench.asked(AGENT, "buyer", "halt").0, 200);
        let id = parked(&mut bench, "resume", "buyer");
        let asked = approval(&bench, &id);
        assert_eq!(
            (
                &asked["route"],
                &asked["preview"]["key"],
                &asked["preview"]["state"]
            ),
            (
                &json!("strategies/desk/echo/buyer/resume"),
                &json!("seat:desk/echo/buyer"),
                &json!("held")
            ),
            "{asked}"
        );
        assert!(asked["preview"]["holds"]["person"].is_string(), "{asked}");

        let path = format!("/verb/approvals/{id}/approve");
        let (status, answer) = bench.post_phone(&stale, &path, "");
        assert_eq!(status, 401, "{answer}");
        let (status, answer) = bench.post_phone(&fresh, &path, "");
        let answer: Value = serde_json::from_str(&answer).expect("JSON");
        assert_eq!(
            (status, &answer["released"], &answer["state"]),
            (200, &json!(["person", "agent"]), &json!("armed")),
            "{answer}"
        );
        assert_eq!(held(&bench, "buyer"), Default::default());
        let index = Index::read(&bench.desk.vault).expect("the index");
        assert!(index.rows[&key("buyer").source()].holds.is_empty());
    }

    /// Your approval of a resume holds to the row it was asked over: a row
    /// armed again since is 409 `consent`, and your hold stays.
    #[test]
    fn approving_a_resume_of_a_row_armed_again_since_is_409_consent() {
        let mut bench = Bench::new(as_is);
        armed_locally(&mut bench, "buyer");
        assert_eq!(bench.asked(TOKEN, "buyer", "halt").0, 200);
        let id = parked(&mut bench, "resume", "buyer");
        bench.propose("buyer", "child", "Buys SPY, again.");
        let digest = bench.digest("buyer");
        assert_eq!(bench.arm(TOKEN, "buyer", &digest).0, 200);
        bench.loaded();
        let (status, answer) = approve(&mut bench, HAND, &id);
        assert_eq!(
            (status, &answer["error"]),
            (409, &json!("consent")),
            "{answer}"
        );
        assert!(held(&bench, "buyer").contains_key(&Holder::Person));
    }

    /// Approving is by hand alone: the agent cannot approve its own ask
    /// (403 `scope`), nor can `local` or a plain page (403 `hand`); it stays
    /// pending, and the agent may withdraw it.
    #[test]
    fn the_agent_cannot_approve_its_own_ask() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.open_lane();
        bench.propose("buyer", "child", "");
        let id = parked(&mut bench, "arm", "buyer");
        for (token, refused) in [(AGENT, "scope"), (TOKEN, "hand"), ("test-page", "hand")] {
            let (status, answer) = approve(&mut bench, token, &id);
            assert_eq!(
                (status, &answer["error"]),
                (403, &json!(refused)),
                "{token}"
            );
        }
        assert_eq!(approval(&bench, &id)["state"], json!("pending"));
        assert!(!armed_at(&bench, "buyer"));
        let (status, _) = bench.post(AGENT, &format!("/verb/approvals/{id}/decline"), "");
        assert_eq!(status, 200);
        assert_eq!(approval(&bench, &id)["state"], json!("declined"));
    }

    /// `name` armed by hand on the by-hand sheet token and loaded, the lane
    /// test seam open.
    fn armed_by_hand(bench: &mut Bench, name: &str) {
        bench.propose(name, "child", "");
        let digest = bench.digest(name);
        assert_eq!(bench.arm(HAND_SHEET, name, &digest).0, 200);
        bench.loaded();
    }

    /// The agent's resume of an approvals-on row you did not hold parks;
    /// your halt after it is a change the card never showed: approving it
    /// is 409 `consent`, and lifts neither your hold nor the agent's.
    #[test]
    fn approving_a_resume_after_you_halted_since_is_409_consent() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.open_lane();
        armed_by_hand(&mut bench, "buyer");
        assert_eq!(bench.asked(AGENT, "buyer", "halt").0, 200);
        let id = parked(&mut bench, "resume", "buyer");
        assert_eq!(bench.asked(TOKEN, "buyer", "halt").0, 200);
        let (status, answer) = approve(&mut bench, HAND, &id);
        assert_eq!(
            (status, &answer["error"]),
            (409, &json!("consent")),
            "{answer}"
        );
        let both: BTreeSet<_> = held(&bench, "buyer").into_keys().collect();
        assert!(
            both.contains(&Holder::Person) && both.contains(&Holder::Agent),
            "{both:?}"
        );
    }

    /// The agent's arm of an armed approvals-on key parks; your halt of the
    /// row after it is a change the card never showed: approving it is 409
    /// `consent` and arms nothing.
    #[test]
    fn approving_an_arm_after_you_halted_the_row_since_is_409_consent() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.open_lane();
        armed_by_hand(&mut bench, "buyer");
        bench.propose("buyer", "child", "Buys SPY, again.");
        let id = parked(&mut bench, "arm", "buyer");
        let mac = |bench: &Bench| {
            Index::read(&bench.desk.vault).expect("the index").rows[&key("buyer").source()]
                .mac
                .clone()
        };
        let was = mac(&bench);
        assert_eq!(bench.asked(TOKEN, "buyer", "halt").0, 200);
        let (status, answer) = approve(&mut bench, HAND, &id);
        assert_eq!(
            (status, &answer["error"]),
            (409, &json!("consent")),
            "{answer}"
        );
        assert_eq!(mac(&bench), was);
    }

    /// The agent's arm of an armed approvals-on key parks; you halt the row
    /// and the agent disarms it, leaving your reason under its key: approving
    /// the arm is 409 `consent`, arms nothing and keeps that reason.
    #[test]
    fn approving_an_arm_after_the_agent_disarmed_your_held_row_is_409_consent() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.open_lane();
        armed_by_hand(&mut bench, "buyer");
        bench.propose("buyer", "child", "Buys SPY, again.");
        let id = parked(&mut bench, "arm", "buyer");
        let halt = json!({"reason": "not today"});
        assert_eq!(bench.act(TOKEN, "buyer", "halt", halt).0, 200);
        assert_eq!(bench.asked(AGENT, "buyer", "disarm").0, 200);
        bench.loaded();
        let (status, answer) = approve(&mut bench, HAND, &id);
        assert_eq!(
            (status, &answer["error"]),
            (409, &json!("consent")),
            "{answer}"
        );
        assert!(
            answer["reason"]
                .as_str()
                .is_some_and(|r| r.contains("since your agent asked")),
            "{answer}"
        );
        assert!(!armed_at(&bench, "buyer"));
        let index = Index::read(&bench.desk.vault).expect("the index");
        assert_eq!(
            index.halted.get(&key("buyer").source()),
            Some(&"not today".to_string())
        );
    }

    /// Where nothing changed since the agent asked, your approval goes
    /// through: a resume of an approvals-on row your agent held, and an arm
    /// again of a key you hold, your hold staying on the row armed again.
    #[test]
    fn an_approval_over_nothing_changed_still_goes_through() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.open_lane();
        armed_by_hand(&mut bench, "buyer");
        assert_eq!(bench.asked(AGENT, "buyer", "halt").0, 200);
        let id = parked(&mut bench, "resume", "buyer");
        let (status, answer) = approve(&mut bench, HAND, &id);
        assert_eq!(
            (status, &answer["released"]),
            (200, &json!(["agent"])),
            "{answer}"
        );

        armed_by_hand(&mut bench, "seller");
        assert_eq!(bench.asked(TOKEN, "seller", "halt").0, 200);
        bench.propose("seller", "child", "Sells SPY.");
        let id = parked(&mut bench, "arm", "seller");
        let (status, answer) = approve(&mut bench, HAND, &id);
        assert_eq!(
            (status, &answer["state"]),
            (200, &json!("armed")),
            "{answer}"
        );
        assert!(held(&bench, "seller").contains_key(&Holder::Person));
    }

    /// A parked strategy ask reads back its public body alone: the arm's
    /// `{digest}`, the resume's `{}`.
    #[test]
    fn a_parked_ask_reads_back_its_public_body_alone() {
        let mut bench = Bench::new(paper_approvals_on);
        bench.open_lane();
        armed_by_hand(&mut bench, "buyer");
        assert_eq!(bench.asked(AGENT, "buyer", "halt").0, 200);
        let resume = parked(&mut bench, "resume", "buyer");
        bench.propose("seller", "child", "");
        let digest = bench.digest("seller");
        let arm = parked(&mut bench, "arm", "seller");
        assert_eq!(approval(&bench, &resume)["body"], json!({}));
        assert_eq!(approval(&bench, &arm)["body"], json!({ "digest": digest }));
    }
}
