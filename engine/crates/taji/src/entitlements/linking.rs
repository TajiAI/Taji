//! The one link in flight: a ceremony verb holds the lock from accept to
//! commit, every other credential verb is refused `linking` meanwhile, and the
//! blocked caller is answered once the result is sealed and its rows minted,
//! never after the boot that binds them.
//!
//! The one vault derive in flight is held the same way ([`Vaulting`](crate::entitlements::linking::Vaulting)): a
//! `vault/{mint,unlock,rekey,prove}` runs its Argon2id derive on a blocking thread,
//! its blocked caller is answered once the outcome lands on the loop, and
//! every other credential verb but `lock` is refused `vault_busy` meanwhile.
//! A `lock` wins over an unlock, by password or device, runs at once over a
//! device enrol (whose write then answers `locked`) or a proof (which answers
//! `locked`) and waits for a mint or a rekey. `vault/{unlock_device,enroll_device}` hold the slot the same way
//! while the device asks, and so does a live `venue/{link,oauth,start}` while the
//! device proves the person is there, before its link takes the link lock; a
//! `venue/cancel` then frees the slot and ends that link.

use crate::wire::Code;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Value, json};
use taji_brokerage::ProviderId;

use crate::wire::{Reply, to_wire};

/// A browser sign-in (`venue/oauth`, `venue/start`): the human's to spend.
pub const SIGN_IN: Duration = Duration::from_secs(5 * 60);
/// A probe (`venue/link`, `venue/redetect`).
pub const PROBE: Duration = Duration::from_secs(90);

#[derive(Debug)]
pub struct InFlight {
    pub verb: String,
    pub record: String,
    pub url: Option<String>,
    pub since_utc: String,
    answer: mpsc::SyncSender<Reply>,
}

/// How a link ended: the 200 body the caller gets, the refusal word, or the
/// venue's own words refusing the login.
pub enum Outcome {
    Linked(Value),
    Refused(Code),
    Denied(String),
}

struct Last {
    verb: String,
    record: String,
    at_utc: String,
    err: Option<String>,
    reason: Option<String>,
    accounts: Vec<String>,
}

#[derive(Default)]
pub struct Linking {
    in_flight: Option<InFlight>,
    last: Option<Last>,
    /// The captured sign-in `venue/start` last spawned `taji-link` for.
    web: Option<ProviderId>,
    /// That `taji-link` child runs: set at its spawn, cleared once the loop
    /// hears it ended.
    web_child: bool,
    /// A pair landed since that child's spawn.
    web_posted: bool,
}

fn busy(record: &str, verb: &str) -> Reply {
    Reply::refusal_with(
        Code::Linking,
        "a link is in flight",
        json!({ "record": record, "verb": verb }),
    )
}

fn now() -> String {
    chrono::DateTime::<chrono::Utc>::from(taji_types::clock::system_now())
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// The record and accept instant of the link in flight, read by [`stage`] from
/// the pool the ceremony runs on; the lock makes it one at a time.
static STARTED: Mutex<Option<(String, Instant)>> = Mutex::new(None);

/// One INFO line for a stage of the link in flight, with its ms since the
/// accept: a link's wall time split by its log alone.
pub fn stage(what: &str) {
    let started = STARTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((record, at)) = started.as_ref() {
        log::info!("link {record}: {what} at {} ms", at.elapsed().as_millis());
    }
}

impl Linking {
    /// Takes the lock, answering the receiver the caller blocks on; the link
    /// already holding it otherwise.
    pub fn begin(
        &mut self,
        verb: &str,
        record: &str,
        url: Option<String>,
    ) -> Result<mpsc::Receiver<Reply>, &InFlight> {
        let (answer, pending) = mpsc::sync_channel(1);
        self.begin_answering(verb, record, url, answer)?;
        Ok(pending)
    }

    /// [`Self::begin`] for a caller already blocked on `answer`: a live link
    /// the device proved first.
    #[allow(
        clippy::unnecessary_unwrap,
        reason = "an `if let` borrow returned early would outlive the `in_flight` write below"
    )]
    pub fn begin_answering(
        &mut self,
        verb: &str,
        record: &str,
        url: Option<String>,
        answer: mpsc::SyncSender<Reply>,
    ) -> Result<(), &InFlight> {
        if self.in_flight.is_some() {
            return Err(self.in_flight.as_ref().expect("held"));
        }
        *STARTED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((record.to_string(), Instant::now()));
        stage(&format!("{verb} accepted"));
        self.in_flight = Some(InFlight {
            verb: verb.to_string(),
            record: record.to_string(),
            url,
            since_utc: now(),
            answer,
        });
        Ok(())
    }

    #[must_use]
    pub fn in_flight(&self) -> Option<&InFlight> {
        self.in_flight.as_ref()
    }

    /// `taji link <provider>` spawned.
    pub fn web_spawned(&mut self, provider: ProviderId) {
        self.web = Some(provider);
        self.web_child = true;
        self.web_posted = false;
    }

    /// Its child ended: one that posted no pair since its spawn is `last`,
    /// refused with `why`; the provider it was spawned for, if it was.
    pub fn web_ended(&mut self, why: &str) -> Option<ProviderId> {
        self.web_child = false;
        let provider = self.web.filter(|_| !self.web_posted)?;
        self.landed("venue/start", provider.wire(), Some(why), None);
        Some(provider)
    }

    /// `last` for a captured sign-in's pair, which the `taji-link` that
    /// `venue/start` spawned posts, not the window.
    pub fn pair_landed(&mut self, provider: ProviderId, err: Option<&str>) {
        self.web_posted = true;
        self.landed("data/link", provider.wire(), err, None);
    }

    /// 409 `linking` naming the link in flight, `None` when idle.
    #[must_use]
    pub fn refusal(&self) -> Option<Reply> {
        self.in_flight
            .as_ref()
            .map(|held| busy(&held.record, &held.verb))
    }

    /// 409 `linking` while a captured sign-in's `taji-link` runs, which a
    /// second one's link would end the stream of; `None` otherwise.
    #[must_use]
    pub fn web_refusal(&self) -> Option<Reply> {
        self.web
            .filter(|_| self.web_child)
            .map(|provider| busy(provider.wire(), "venue/start"))
    }

    pub fn set_url(&mut self, url: String) {
        if let Some(held) = &mut self.in_flight {
            held.url = Some(url);
        }
    }

    /// Writes `last`, answers the blocked caller, and frees the lock.
    pub fn finish(&mut self, outcome: Outcome) {
        let Some(held) = self.in_flight.take() else {
            return;
        };
        let (reply, err, reason, accounts) = match outcome {
            Outcome::Linked(body) => {
                let accounts = body["accounts"]
                    .as_array()
                    .map(|rows| {
                        (rows.iter())
                            .filter_map(|row| row["id"].as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                (Reply::json(200, &body), None, None, accounts)
            }
            Outcome::Refused(code) => (
                Reply::refusal_with(
                    code,
                    code.as_str().replace('_', " "),
                    json!({ "record": held.record }),
                ),
                Some(code.as_str().to_string()),
                None,
                Vec::new(),
            ),
            Outcome::Denied(reason) => (
                Reply::refusal_with(Code::Denied, &reason, json!({ "record": held.record })),
                Some(Code::Denied.as_str().to_string()),
                Some(reason),
                Vec::new(),
            ),
        };
        self.last = Some(Last {
            verb: held.verb,
            record: held.record,
            at_utc: now(),
            err,
            reason,
            accounts,
        });
        let _ = held.answer.try_send(reply);
        stage("answered");
        *STARTED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    /// `last` for a link that held no lock: a web sign-in's or a data key's.
    pub fn landed(&mut self, verb: &str, record: &str, err: Option<&str>, reason: Option<&str>) {
        self.last = Some(Last {
            verb: verb.to_string(),
            record: record.to_string(),
            at_utc: now(),
            err: err.map(str::to_string),
            reason: reason.map(str::to_string),
            accounts: Vec::new(),
        });
    }

    /// Ends the link in flight `cancelled`, answering its record; 409 `idle`.
    pub fn cancel(&mut self) -> Result<String, Reply> {
        let record = self
            .in_flight
            .as_ref()
            .map(|held| held.record.clone())
            .ok_or_else(|| Reply::refusal(Code::Idle, "no link is in flight"))?;
        self.finish(Outcome::Refused(Code::Cancelled));
        Ok(record)
    }

    /// `(linking, last)` as `/read/link` carries them.
    #[must_use]
    pub fn node(&self) -> (Value, Value) {
        let linking = self
            .in_flight
            .as_ref()
            .map_or_else(LinkInFlight::default, |held| LinkInFlight {
                verb: Some(held.verb.clone()),
                record: Some(held.record.clone()),
                url: held.url.clone(),
                since_utc: Some(held.since_utc.clone()),
            });
        let last = self
            .last
            .as_ref()
            .map_or_else(LastLink::default, |last| LastLink {
                verb: Some(last.verb.clone()),
                record: Some(last.record.clone()),
                at_utc: Some(last.at_utc.clone()),
                ok: Some(last.err.is_none()),
                err: last.err.clone(),
                reason: last.reason.clone(),
                accounts: Some(last.accounts.clone()),
            });
        (to_wire(linking), to_wire(last))
    }
}

/// The link in flight, every member `null` when idle.
#[derive(Default, Serialize, JsonSchema)]
pub struct LinkInFlight {
    /// The ceremony verb, `venue/link`, `venue/oauth`, `venue/start` or `data/link`.
    pub verb: Option<String>,
    /// The record it links.
    pub record: Option<String>,
    /// The sign-in page the kernel opened, `null` for a probe and until the page is known.
    pub url: Option<String>,
    /// When it began, an ISO 8601 UTC time.
    pub since_utc: Option<String>,
}

/// The last link this run ended, every member `null` before one: what a client whose call dropped reads for its verdict.
#[derive(Default, Serialize, JsonSchema)]
pub struct LastLink {
    /// The ceremony verb, `venue/link`, `venue/oauth`, `venue/start` or `data/link`.
    pub verb: Option<String>,
    /// The record it linked.
    pub record: Option<String>,
    /// When it ended, an ISO 8601 UTC time.
    pub at_utc: Option<String>,
    /// Whether it linked.
    pub ok: Option<bool>,
    /// Its refusal word, `cancelled` included, `null` when it linked.
    pub err: Option<String>,
    /// The vendor's own words when it gave some.
    pub reason: Option<String>,
    /// The handles of the record it sealed.
    pub accounts: Option<Vec<String>>,
}

/// The vault verb deriving off the loop: its blocked caller, the token its
/// outcome must still hold to land, whether a lock ended it first, and the
/// locks waiting for it.
pub struct Deriving {
    pub verb: &'static str,
    pub dir: std::path::PathBuf,
    token: u64,
    /// A lock took the session while this unlock, enrol or proof derived:
    /// what an unlock opened is dropped, and each answers `locked`.
    pub locked: bool,
    /// The locks posted while this mint or rekey derived, each run once it
    /// has landed.
    pub locks: Vec<mpsc::SyncSender<Reply>>,
    answer: mpsc::SyncSender<Reply>,
}

impl Deriving {
    /// Answers the blocked caller.
    pub fn answer(self, reply: Reply) {
        let _ = self.answer.try_send(reply);
    }

    /// The blocked caller's sender, for the link a device proof let through.
    #[must_use]
    pub fn into_answer(self) -> mpsc::SyncSender<Reply> {
        self.answer
    }
}

#[derive(Default)]
pub struct Vaulting {
    in_flight: Option<Deriving>,
    tokens: u64,
}

impl Vaulting {
    /// Takes the slot for `verb` over `dir`: the token its outcome carries
    /// and the receiver the caller blocks on; 409 `vault_busy` while another
    /// derives.
    pub fn begin(
        &mut self,
        verb: &'static str,
        dir: std::path::PathBuf,
    ) -> Result<(u64, mpsc::Receiver<Reply>), Reply> {
        if let Some(refused) = self.refusal() {
            return Err(refused);
        }
        let (answer, pending) = mpsc::sync_channel(1);
        self.tokens += 1;
        self.in_flight = Some(Deriving {
            verb,
            dir,
            token: self.tokens,
            locked: false,
            locks: Vec::new(),
            answer,
        });
        Ok((self.tokens, pending))
    }

    #[must_use]
    pub fn in_flight(&self) -> Option<&Deriving> {
        self.in_flight.as_ref()
    }

    /// 409 `vault_busy` naming the verb deriving, `None` when idle.
    #[must_use]
    pub fn refusal(&self) -> Option<Reply> {
        self.in_flight.as_ref().map(|held| {
            Reply::refusal_with(
                Code::VaultBusy,
                "a vault verb is deriving its key",
                json!({ "verb": held.verb }),
            )
        })
    }

    /// A lock posted while this derives. Over an unlock it wins: marked, so
    /// the vault the unlock opens is dropped when it lands, and `None`, the
    /// lock running now. Over a device enrol or a proof, a link's included, it
    /// runs now, marked too: the enrol answers `locked` whether or not its
    /// write landed first, the proof whatever it found. Over a
    /// mint or a rekey it waits, ordered after the land as it was behind the
    /// inline verb: the receiver its caller blocks on. `None` when idle.
    pub fn lock(&mut self) -> Option<mpsc::Receiver<Reply>> {
        let held = self.in_flight.as_mut()?;
        if matches!(
            held.verb,
            "vault/unlock"
                | "vault/unlock_device"
                | "vault/enroll_device"
                | "vault/prove"
                | "venue/link"
                | "venue/oauth"
                | "venue/start"
        ) {
            held.locked = true;
            return None;
        }
        // A rekey's derive holds the vault guard, so a zeroize now would race
        // its write; a mint's vault is not the session's until it lands.
        let (answer, pending) = mpsc::sync_channel(1);
        held.locks.push(answer);
        Some(pending)
    }

    /// The derive in flight, freeing the slot whatever its token: a cancelled
    /// link's proof, whose outcome then lands nothing.
    pub fn abandon(&mut self) -> Option<Deriving> {
        self.in_flight.take()
    }

    /// The derive `token` names, freeing the slot; `None` for any other.
    pub fn settle(&mut self, token: u64) -> Option<Deriving> {
        self.in_flight.take_if(|held| held.token == token)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_vault_verb_during_a_derive_is_refused_naming_it() {
        let mut vaulting = Vaulting::default();
        let (token, _pending) = vaulting
            .begin("vault/unlock", std::path::PathBuf::from("/nowhere"))
            .expect("idle");
        let refused = vaulting
            .begin("vault/mint", std::path::PathBuf::from("/nowhere"))
            .expect_err("one derives");
        assert_eq!(refused.status, 409);
        assert_eq!(
            body(&refused),
            json!({ "error": "vault_busy", "reason": "a vault verb is deriving its key", "verb": "vault/unlock" })
        );
        assert!(
            vaulting.settle(token + 1).is_none(),
            "another token lands nothing"
        );
        assert!(vaulting.lock().is_none(), "a lock wins over an unlock");
        let held = vaulting.settle(token).expect("its own token lands");
        assert!(held.locked);
        assert!(vaulting.refusal().is_none());
        assert!(vaulting.lock().is_none(), "nothing derives");
        let (token, _pending) = vaulting
            .begin("vault/rekey", std::path::PathBuf::from("/nowhere"))
            .expect("idle");
        let _waits = vaulting.lock().expect("a lock waits for a rekey");
        let held = vaulting.settle(token).expect("its own token lands");
        assert!(!held.locked);
        assert_eq!(held.locks.len(), 1);
    }

    /// A lock wins over a device unlock as over a password one, and runs at
    /// once over a device enrol, marking it: the enrol answers `locked`
    /// whether or not its write landed first.
    #[test]
    fn a_lock_wins_over_a_device_ask() {
        let mut vaulting = Vaulting::default();
        let (token, _pending) = vaulting
            .begin("vault/unlock_device", std::path::PathBuf::from("/nowhere"))
            .expect("idle");
        assert!(
            vaulting.lock().is_none(),
            "a lock wins over a device unlock"
        );
        let held = vaulting.settle(token).expect("its own token lands");
        assert!(held.locked);
        let (token, _pending) = vaulting
            .begin("vault/enroll_device", std::path::PathBuf::from("/nowhere"))
            .expect("idle");
        assert!(vaulting.lock().is_none(), "a lock runs over an enrol");
        let held = vaulting.settle(token).expect("its own token lands");
        assert!(held.locked);
        assert!(held.locks.is_empty());
        let (token, _pending) = vaulting
            .begin("vault/prove", std::path::PathBuf::from("/nowhere"))
            .expect("idle");
        assert!(vaulting.lock().is_none(), "a lock runs over a proof");
        let held = vaulting.settle(token).expect("its own token lands");
        assert!(held.locked);
        assert!(held.locks.is_empty());
    }

    fn body(reply: &Reply) -> Value {
        serde_json::from_slice(&reply.body).expect("json")
    }

    #[test]
    fn a_second_link_during_one_in_flight_is_refused_naming_it() {
        let mut linking = Linking::default();
        let _pending = linking
            .begin("venue/oauth", "tradestation", None)
            .expect("idle");
        let held = linking
            .begin("venue/link", "alpaca", None)
            .expect_err("the lock is held");
        assert_eq!(
            (held.verb.as_str(), held.record.as_str()),
            ("venue/oauth", "tradestation")
        );
        let refused = linking.refusal().expect("held");
        assert_eq!(refused.status, 409);
        assert_eq!(
            body(&refused),
            json!({ "error": "linking", "reason": "a link is in flight", "record": "tradestation", "verb": "venue/oauth" })
        );
    }

    #[test]
    fn cancel_ends_the_link_cancelled() {
        let mut linking = Linking::default();
        let pending = linking
            .begin("venue/start", "robinhood-agentic", None)
            .expect("idle");
        assert_eq!(linking.cancel().expect("in flight"), "robinhood-agentic");
        let answered = pending.recv().expect("answered");
        assert_eq!(answered.status, 409);
        assert_eq!(
            body(&answered),
            json!({ "error": "cancelled", "reason": "cancelled", "record": "robinhood-agentic" })
        );
        assert!(linking.in_flight().is_none());
        assert_eq!(linking.node().1["err"], "cancelled");
    }

    #[test]
    fn cancel_when_idle_is_refused() {
        let refused = Linking::default().cancel().expect_err("idle");
        assert_eq!(refused.status, 409);
        assert_eq!(
            body(&refused),
            json!({ "error": "idle", "reason": "no link is in flight" })
        );
    }

    #[test]
    fn finishing_clears_the_lock_and_writes_last() {
        let mut linking = Linking::default();
        let pending = linking.begin("venue/link", "alpaca", None).expect("idle");
        let linked = json!({
            "record": "alpaca",
            "venue": "alpaca",
            "accounts": [{ "id": "alpaca_paper_0000", "bound": true, "reason": null }],
            "tier": "basic",
        });
        linking.finish(Outcome::Linked(linked.clone()));
        let answered = pending.recv().expect("answered");
        assert_eq!((answered.status, body(&answered)), (200, linked));
        assert!(linking.refusal().is_none());
        let last = linking.node().1;
        assert_eq!(
            (
                &last["verb"],
                &last["record"],
                &last["ok"],
                &last["err"],
                &last["accounts"]
            ),
            (
                &json!("venue/link"),
                &json!("alpaca"),
                &json!(true),
                &Value::Null,
                &json!(["alpaca_paper_0000"])
            )
        );
        assert!(
            linking.begin("venue/link", "ibkr", None).is_ok(),
            "the lock is free"
        );
    }

    #[test]
    fn finishing_denied_keeps_the_vendors_words_as_reason() {
        let mut linking = Linking::default();
        let pending = linking
            .begin("venue/link", "tradovate-demo", None)
            .expect("idle");
        linking.finish(Outcome::Denied(
            "Incorrect username or password".to_string(),
        ));
        let answered = pending.recv().expect("answered");
        assert_eq!(answered.status, 409);
        assert_eq!(
            body(&answered),
            json!({
                "error": "denied",
                "reason": "Incorrect username or password",
                "record": "tradovate-demo",
            })
        );
        let last = linking.node().1;
        assert_eq!(
            (
                &last["verb"],
                &last["record"],
                &last["ok"],
                &last["err"],
                &last["reason"],
                &last["accounts"],
            ),
            (
                &json!("venue/link"),
                &json!("tradovate-demo"),
                &json!(false),
                &json!("denied"),
                &json!("Incorrect username or password"),
                &json!([]),
            )
        );
    }

    #[test]
    fn a_link_that_held_no_lock_lands_as_last_alone() {
        let mut linking = Linking::default();
        linking.landed("data/link", "robinhood-agentic", Some("rejected"), None);
        let (held, last) = linking.node();
        assert_eq!(held["record"], Value::Null);
        assert_eq!(
            (&last["verb"], &last["record"], &last["ok"], &last["err"]),
            (
                &json!("data/link"),
                &json!("robinhood-agentic"),
                &json!(false),
                &json!("rejected")
            )
        );
        assert!(last["at_utc"].is_string());
        assert!(linking.refusal().is_none(), "no lock is taken");
    }

    #[test]
    fn a_web_child_ended_with_no_pair_since_its_spawn_is_refused() {
        let mut linking = Linking::default();
        let web = taji_robinhood::provider();
        linking.web_spawned(web);
        assert!(linking.web_refusal().is_some());
        assert!(linking.web_ended("ended").is_some(), "nothing landed");
        assert!(linking.web_refusal().is_none());
        let last = linking.node().1;
        assert_eq!(
            (&last["verb"], &last["record"], &last["err"]),
            (
                &json!("venue/start"),
                &json!("robinhood-agentic"),
                &json!("ended")
            )
        );
        assert!(
            linking.web_ended("again").is_some(),
            "a refusal is not a pair posted"
        );
        linking.web_spawned(web);
        linking.pair_landed(web, None);
        assert!(linking.web_ended("ended").is_none(), "its pair landed");
        assert_eq!(linking.node().1["ok"], true);
        linking.web_spawned(web);
        assert!(
            linking.web_ended("ended").is_some(),
            "a spawn forgets the pair before it"
        );
    }

    #[test]
    fn the_node_reads_linking_then_last() {
        let mut linking = Linking::default();
        let (held, last) = linking.node();
        assert_eq!(held["verb"], Value::Null);
        assert_eq!(held.as_object().map(|fields| fields.len()), Some(4));
        assert_eq!(last.as_object().map(|fields| fields.len()), Some(7));
        assert!(last.as_object().unwrap().values().all(Value::is_null));
        let _pending = linking
            .begin("venue/oauth", "tradestation", None)
            .expect("idle");
        linking.set_url("https://signin.example/authorize".to_string());
        let (held, last) = linking.node();
        assert_eq!(held["record"], "tradestation");
        assert_eq!(held["verb"], "venue/oauth");
        assert_eq!(held["url"], "https://signin.example/authorize");
        assert!(held["since_utc"].is_string());
        assert_eq!(last["record"], Value::Null);
        linking.finish(Outcome::Refused(Code::Denied));
        let (held, last) = linking.node();
        assert_eq!(held["verb"], Value::Null);
        assert_eq!(last["ok"], false);
        assert_eq!(last["err"], "denied");
        assert_eq!(last["record"], "tradestation");
        assert_eq!(last["accounts"], json!([]));
    }
}
